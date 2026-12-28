//! Which window is under the pointer, and giving it the keyboard focus.

use crate::ax;
use crate::event::cg_point;
use crate::ffi::Ref;
use crate::private::private_fn;
use mou_core::types::Point;
use objc2_core_foundation::{CFArray, CFDictionary, CFRetained, CFString, CFType, CGPoint};
use objc2_core_graphics::{CGWindowListCopyWindowInfo, CGWindowListOption};
use std::cell::Cell;
use std::time::Duration;

type Psn = [u32; 2];

private_fn!(fn main_connection = c"SLSMainConnectionID" () -> i32);
private_fn!(fn find_window = c"SLSFindWindowAndOwner"
    (i32, i32, i32, i32, *mut CGPoint, *mut CGPoint, *mut u32, *mut i32) -> i32);
private_fn!(fn connection_pid = c"SLSConnectionGetPID" (i32, *mut i32) -> i32);
private_fn!(fn process_for_pid = c"GetProcessForPID" (i32, *mut Psn) -> i32);
private_fn!(fn set_front_process = c"_SLPSSetFrontProcessWithOptions" (*mut Psn, u32, u32) -> i32);
private_fn!(fn post_record = c"SLPSPostEventRecordTo" (*mut Psn, *mut u8) -> i32);
private_fn!(pub(crate) fn ax_window_id = c"_AXUIElementGetWindow" (Ref, *mut u32) -> i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub id: u32,
    pub pid: i32,
}

/// Finds the window under a point. Usually takes 0.1 ms, but sometimes several, so it must not be called
/// while an event waits.
pub fn at(p: Point) -> Option<Window> {
    let (connection, find, pid_of) = (main_connection()?, find_window()?, connection_pid()?);
    let mut point = cg_point(p);
    let mut local = CGPoint { x: 0.0, y: 0.0 };
    let (mut id, mut owner, mut pid) = (0_u32, 0_i32, 0_i32);
    // SAFETY: all pointers are valid out parameters.
    let found = unsafe {
        find(connection(), 0, 1, 0, &raw mut point, &raw mut local, &raw mut id, &raw mut owner) == 0
    };
    if !found || id == 0 {
        return None;
    }
    // The pointer mostly stays above the same window, and a window never changes its process.
    if let Some((w, _)) = LAST.get().filter(|(w, o)| (w.id, *o) == (id, owner)) {
        return Some(w);
    }
    // SAFETY: the pointer is a valid out parameter.
    let known = unsafe { pid_of(owner, &raw mut pid) == 0 };
    let w = (known && pid > 0).then_some(Window { id, pid })?;
    LAST.set(Some((w, owner)));
    Some(w)
}

thread_local! {
    /// The last window that was found, with its connection to the window server.
    static LAST: Cell<Option<(Window, i32)>> = const { Cell::new(None) };
}

/// Size of the record that `SLPSPostEventRecordTo` expects.
const RECORD: usize = 0xf8;

fn record(window: u32) -> [u8; RECORD] {
    let mut r = [0; RECORD];
    r[0x04] = RECORD as u8;
    r[0x3c..0x40].copy_from_slice(&window.to_ne_bytes());
    r
}

/// Gives a window the keyboard focus without raising it. Apple does not document
/// this event record.
pub fn focus(w: Window, previous: Option<Window>) -> bool {
    let (Some(psn_of), Some(front), Some(post)) = (process_for_pid(), set_front_process(), post_record())
    else {
        return false;
    };
    let mut psn: Psn = [0; 2];
    // SAFETY: `psn` is a valid out parameter.
    if unsafe { psn_of(w.pid, &raw mut psn) } != 0 {
        return false;
    }
    // SAFETY: `psn` and the record are valid for the call, and the record has the expected size.
    let mut send = |mut r: [u8; RECORD]| unsafe { post(&raw mut psn, r.as_mut_ptr()) == 0 };

    // Between two windows of one app, the app has to be told explicitly which one loses the focus.
    if let Some(old) = previous.filter(|p| p.pid == w.pid && p.id != w.id) {
        const LOSES: u8 = 2;
        const GAINS: u8 = 1;
        for (id, state) in [(old.id, LOSES), (w.id, GAINS)] {
            let mut r = record(id);
            r[0x08] = 0x0d;
            r[0x8a] = state;
            send(r);
            if state == LOSES {
                std::thread::sleep(Duration::from_millis(40));
            }
        }
    }
    const USER_ACTION: u32 = 0x200;
    // SAFETY: as above.
    if unsafe { front(&raw mut psn, w.id, USER_ACTION) } != 0 {
        return false;
    }
    let mut send = |mut r: [u8; RECORD]| {
        // SAFETY: as above.
        unsafe { post(&raw mut psn, r.as_mut_ptr()) == 0 }
    };
    // A click that is outside of the window makes it the key window.
    let mut r = record(w.id);
    r[0x3a] = 0x10;
    r[0x20..0x30].fill(0xff);
    [1, 2].into_iter().all(|step| {
        r[0x08] = step;
        send(r)
    })
}

/// The focused window of an app.
pub fn focused(pid: i32) -> Option<Window> {
    let w = ax::Element::app(pid)?.element("AXFocusedWindow")?;
    Some(Window { id: w.window_id()?, pid })
}

/// Brings a window to the front.
pub fn raise(w: Window) {
    if let Some(app) = ax::Element::app(w.pid) {
        for window in app.elements("AXWindows").iter().filter(|e| e.window_id() == Some(w.id)) {
            window.perform("AXRaise");
        }
    }
}

fn describe(id: u32, option: CGWindowListOption) -> Vec<i64> {
    let Some(list) = CGWindowListCopyWindowInfo(option, id) else { return Vec::new() };
    // SAFETY: the function returns an array of dictionaries with string keys.
    let list = unsafe { CFRetained::cast_unchecked::<CFArray<CFDictionary<CFString, CFType>>>(list) };
    let key = CFString::from_str("kCGWindowLayer");
    list.iter().filter_map(|w| crate::cf::to_i64(&*w.get(&key)?)).collect()
}

/// Whether it is an ordinary window, and not the desktop, a menu, the Dock, or Mission Control. Can take
/// milliseconds.
pub fn is_ordinary(w: Window) -> bool {
    describe(w.id, CGWindowListOption::OptionIncludingWindow).first() == Some(&0)
}

/// Whether any menu is open. Can take milliseconds.
pub fn is_menu_open() -> bool {
    const POP_UP_MENU: i64 = 101;
    describe(0, CGWindowListOption::OptionOnScreenOnly).contains(&POP_UP_MENU)
}
