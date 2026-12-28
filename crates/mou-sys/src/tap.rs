//! Event taps: the place where mou sees events before apps do.

use crate::event::RawEvent;
use crate::guard::guard;
use crate::permission;
use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, CFRunLoopSource, kCFRunLoopCommonModes};
use objc2_core_graphics::{
    CGError, CGEvent, CGEventTapInformation, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType, CGGetEventTapList,
};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapKind {
    /// Buttons, the wheel, and changes of modifier keys.
    Buttons,
    /// Pointer movement.
    Motion,
    /// Key presses, only to add a held modifier. Which key it is does not get read.
    Keys,
}

impl TapKind {
    fn mask(self) -> u64 {
        use CGEventType as T;
        let types: &[T] = match self {
            Self::Buttons => &[
                T::LeftMouseDown,
                T::LeftMouseUp,
                T::RightMouseDown,
                T::RightMouseUp,
                T::OtherMouseDown,
                T::OtherMouseUp,
                T::ScrollWheel,
                T::FlagsChanged,
            ],
            Self::Motion => &[T::MouseMoved, T::LeftMouseDragged, T::RightMouseDragged, T::OtherMouseDragged],
            Self::Keys => &[T::KeyDown, T::KeyUp],
        };
        types.iter().fold(0, |m, t| m | 1 << t.0)
    }
}

/// Processes other than mou that change the wheel or the extra buttons for the whole Mac right now. macOS keeps
/// the list, so no other app has to be known by name.
pub fn others() -> Vec<i32> {
    const MAX: usize = 64;
    let mut list = Vec::<CGEventTapInformation>::with_capacity(MAX);
    let mut count = 0;
    // SAFETY: there is room for `MAX` entries, and macOS writes `count` of them, which are plain numbers.
    unsafe {
        if CGGetEventTapList(MAX as u32, list.as_mut_ptr(), &raw mut count) != CGError::Success {
            return Vec::new();
        }
        list.set_len((count as usize).min(MAX));
    }
    let mask = 1 << CGEventType::ScrollWheel.0 | 1 << CGEventType::OtherMouseDown.0;
    let me = std::process::id() as i32;
    let mut out: Vec<i32> = list
        .iter()
        .filter(|t| t.enabled && t.options == CGEventTapOptions::Default && t.eventsOfInterest & mask != 0)
        .filter(|t| t.processBeingTapped == 0 && t.tappingProcess != me)
        .map(|t| t.tappingProcess)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Returns whether the event may pass.
type Handler = Box<dyn FnMut(&RawEvent<'_>) -> bool>;

struct Shared {
    handler: RefCell<Handler>,
    port: RefCell<Option<CFRetained<CFMachPort>>>,
    wanted: Cell<bool>,
    interrupted: Cell<u32>,
}

/// A tap on the current thread's run loop.
pub struct Tap {
    port: CFRetained<CFMachPort>,
    source: CFRetained<CFRunLoopSource>,
    shared: Box<Shared>,
}

unsafe extern "C-unwind" fn callback(
    _: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    info: *mut c_void,
) -> *mut CGEvent {
    // On any problem the event passes unchanged.
    guard(event.as_ptr(), || {
        // SAFETY: `info` points to the `Shared` box of a `Tap`, which invalidates the port before freeing it.
        let shared = unsafe { &*info.cast::<Shared>() };
        if kind == CGEventType::TapDisabledByTimeout || kind == CGEventType::TapDisabledByUserInput {
            // The notice also comes after mou has switched the tap off itself, perhaps when it is on again.
            if shared.wanted.get()
                && let Some(port) = &*shared.port.borrow()
                && !CGEvent::tap_is_enabled(port)
            {
                shared.interrupted.set(shared.interrupted.get() + 1);
                if permission::may_have_taps() {
                    CGEvent::tap_enable(port, true);
                }
            }
            return event.as_ptr();
        }
        // SAFETY: macOS keeps the event alive during the callback.
        let raw = RawEvent::new(unsafe { event.as_ref() }, kind);
        let Ok(mut handler) = shared.handler.try_borrow_mut() else { return event.as_ptr() };
        if handler(&raw) { event.as_ptr() } else { std::ptr::null_mut() }
    })
}

impl Tap {
    /// Creates a disabled tap. `None` without permission.
    pub fn new(kind: TapKind, handler: impl FnMut(&RawEvent<'_>) -> bool + 'static) -> Option<Self> {
        Self::at(CGEventTapLocation::HIDEventTap, kind, handler)
    }

    /// Sees buttons and the wheel after mou's own taps, together with everything mou has posted. For checks.
    pub fn after(handler: impl FnMut(&RawEvent<'_>) -> bool + 'static) -> Option<Self> {
        Self::at(CGEventTapLocation::SessionEventTap, TapKind::Buttons, handler)
    }

    fn at(
        place: CGEventTapLocation,
        kind: TapKind,
        handler: impl FnMut(&RawEvent<'_>) -> bool + 'static,
    ) -> Option<Self> {
        let shared = Box::new(Shared {
            handler: RefCell::new(Box::new(handler)),
            port: RefCell::new(None),
            wanted: Cell::new(false),
            interrupted: Cell::new(0),
        });
        // SAFETY: the callback has the right signature, and `shared` stays at its address until `drop` has
        // invalidated the port.
        let port = unsafe {
            CGEvent::tap_create(
                place,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::Default,
                kind.mask(),
                Some(callback),
                std::ptr::from_ref(&*shared).cast_mut().cast(),
            )
        }?;
        CGEvent::tap_enable(&port, false);
        *shared.port.borrow_mut() = Some(port.clone());
        let source = CFMachPort::new_run_loop_source(None, Some(&port), 0)?;
        let run_loop = CFRunLoop::current()?;
        // SAFETY: reads a constant string of the framework.
        run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        Some(Self { port, source, shared })
    }

    pub fn enable(&self, on: bool) {
        if self.shared.wanted.replace(on) != on {
            CGEvent::tap_enable(&self.port, on);
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.shared.wanted.get()
    }

    /// Turns the tap on again if macOS switched it off without a notice. Returns false if it has to go. Whether
    /// mou still has the permission is up to the caller, because one answer is enough for all taps.
    pub fn check(&self) -> bool {
        if !self.shared.wanted.get() || CGEvent::tap_is_enabled(&self.port) {
            return true;
        }
        if !permission::may_have_taps() {
            return false;
        }
        CGEvent::tap_enable(&self.port, true);
        CGEvent::tap_is_enabled(&self.port)
    }

    /// How often macOS switched the tap off.
    pub fn interruptions(&self) -> u32 {
        self.shared.interrupted.get()
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        CGEvent::tap_enable(&self.port, false);
        self.source.invalidate();
        self.port.invalidate();
    }
}
