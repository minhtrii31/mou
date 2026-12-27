//! Global shortcuts. They work without any permission, and macOS reports only these exact combinations.

use crate::ffi::{self, EventHotKeyID, EventTypeSpec};
use crate::guard::guard;
use crate::keymap::KeyMap;
use mou_core::keys::Combo;
use mou_core::types::Mods;
use objc2::MainThreadMarker;
use std::cell::RefCell;
use std::ffi::c_void;

const fn four(c: [u8; 4]) -> u32 {
    u32::from_be_bytes(c)
}

const SIGNATURE: u32 = four(*b"mou1");
const EVENT_CLASS_KEYBOARD: u32 = four(*b"keyb");
const EVENT_HOT_KEY_PRESSED: u32 = 5;
const PARAM_DIRECT_OBJECT: u32 = four(*b"----");
const TYPE_HOT_KEY_ID: u32 = four(*b"hkid");
const NOT_HANDLED: i32 = -9874;

type Pressed = Box<dyn Fn(u32)>;

/// Registered shortcuts, each with a number that the callback gets.
pub struct HotKeys {
    handler: *mut c_void,
    registered: RefCell<Vec<*mut c_void>>,
    _callback: Box<Pressed>,
    _main: MainThreadMarker,
}

unsafe extern "C" fn handle(_: *mut c_void, event: *mut c_void, context: *mut c_void) -> i32 {
    guard(NOT_HANDLED, || {
        let mut id = EventHotKeyID::default();
        // SAFETY: the event is valid during the callback, and `id` has the requested type and size.
        let r = unsafe {
            ffi::GetEventParameter(
                event,
                PARAM_DIRECT_OBJECT,
                TYPE_HOT_KEY_ID,
                std::ptr::null_mut(),
                size_of::<EventHotKeyID>(),
                std::ptr::null_mut(),
                (&raw mut id).cast(),
            )
        };
        if r != 0 || id.signature != SIGNATURE {
            return NOT_HANDLED;
        }
        // SAFETY: `context` is the box owned by `HotKeys`, which removes the handler before freeing it.
        let f = unsafe { &*context.cast::<Pressed>() };
        f(id.id);
        0
    })
}

impl HotKeys {
    pub fn new(mtm: MainThreadMarker, callback: impl Fn(u32) + 'static) -> Option<Self> {
        let callback: Box<Pressed> = Box::new(Box::new(callback));
        let kind = EventTypeSpec { class: EVENT_CLASS_KEYBOARD, kind: EVENT_HOT_KEY_PRESSED };
        let mut handler = std::ptr::null_mut();
        // SAFETY: all pointers are valid during the call; the context lives until `drop`.
        let r = unsafe {
            ffi::InstallEventHandler(
                ffi::GetApplicationEventTarget(),
                handle,
                1,
                &raw const kind,
                std::ptr::from_ref(&*callback).cast_mut().cast(),
                &raw mut handler,
            )
        };
        (r == 0).then(|| Self { handler, registered: RefCell::default(), _callback: callback, _main: mtm })
    }

    /// Replaces all shortcuts. Returns the ones another program already uses.
    pub fn set(&self, keys: &[(u32, Combo)], map: &KeyMap) -> Vec<Combo> {
        self.clear();
        let mut failed = Vec::new();
        for (id, combo) in keys {
            let Ok((mods, key)) = combo.as_hotkey() else { continue };
            // The numbers are Carbon's `cmdKey`, `shiftKey`, `optionKey`, and `controlKey`.
            let carbon =
                [(Mods::CMD, 0x100), (Mods::SHIFT, 0x200), (Mods::OPTION, 0x800), (Mods::CTRL, 0x1000)]
                    .iter()
                    .filter(|(m, _)| mods.has(*m))
                    .fold(0, |a, (_, bit)| a | bit);
            let mut out = std::ptr::null_mut();
            // SAFETY: plain values and a valid out parameter.
            let r = unsafe {
                ffi::RegisterEventHotKey(
                    map.code(key, mods).into(),
                    carbon,
                    EventHotKeyID { signature: SIGNATURE, id: *id },
                    ffi::GetApplicationEventTarget(),
                    0,
                    &raw mut out,
                )
            };
            if r == 0 && !out.is_null() {
                self.registered.borrow_mut().push(out);
            } else {
                failed.push(combo.clone());
            }
        }
        failed
    }

    pub fn clear(&self) {
        for k in self.registered.borrow_mut().drain(..) {
            // SAFETY: each reference came from RegisterEventHotKey and is used once.
            unsafe { ffi::UnregisterEventHotKey(k) };
        }
    }
}

impl Drop for HotKeys {
    fn drop(&mut self) {
        self.clear();
        // SAFETY: the handler was installed by `new` and is removed once.
        unsafe { ffi::RemoveEventHandler(self.handler) };
    }
}
