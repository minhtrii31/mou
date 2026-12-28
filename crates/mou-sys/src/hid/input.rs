//! Observe mouse activity when a CoreGraphics event has lost its sender.

use crate::guard::guard;
use crate::{MainThreadMarker, cf, ffi, rawhid};
use mou_core::types::{Button, DeviceInfo};
use objc2_core_foundation::{
    CFArray, CFDictionary, CFNumber, CFRetained, CFRunLoop, CFString, CFType, kCFRunLoopCommonModes,
};
use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;

/// An input observer on the main run loop. Dropping it stops observation.
pub struct MouseInput {
    device: CFRetained<CFType>,
    run_loop: CFRetained<CFRunLoop>,
    _context: Box<Observer>,
}

type Callback = dyn Fn(Option<(Button, bool)>, u64);

struct Observer {
    callback: Rc<Callback>,
    down: Cell<u32>,
}

/// Subscribe only to buttons, and with `motion` to the X and Y axes, even on a composite receiver.
fn elements(motion: bool) -> CFRetained<CFArray<CFDictionary<CFString, CFNumber>>> {
    let page = CFString::from_str("UsagePage");
    let usage = CFString::from_str("Usage");
    let buttons = CFNumber::new_i64(9);
    let desktop = CFNumber::new_i64(1);
    let axis = |n| CFDictionary::from_slices(&[&*page, &*usage], &[&*desktop, &*CFNumber::new_i64(n)]);
    let mut all = vec![CFDictionary::from_slices(&[&*page], &[&*buttons])];
    if motion {
        all.extend([axis(0x30), axis(0x31)]);
    }
    CFArray::from_retained_objects(&all)
}

unsafe extern "C" fn input(context: *mut c_void, result: i32, _: *mut c_void, value: ffi::Ref) {
    guard((), || {
        if result != 0 || value.is_null() {
            return;
        }
        // SAFETY: the device lends the value and its element for this callback. The observer stays
        // at its address until the device is unscheduled on this same run loop.
        let (observer, page, usage, ticks) = unsafe {
            let element = ffi::IOHIDValueGetElement(value);
            if element.is_null() {
                return;
            }
            (
                &*context.cast::<Observer>(),
                ffi::IOHIDElementGetUsagePage(element),
                ffi::IOHIDElementGetUsage(element),
                ffi::IOHIDValueGetTimeStamp(value),
            )
        };
        // SAFETY: the borrowed value is still valid. Only read the matched button and axis values.
        let read = || unsafe { ffi::IOHIDValueGetIntegerValue(value) };
        let change = match (page, usage) {
            (9, 1..=32) => {
                let bit = 1 << (usage - 1);
                let down = read() != 0;
                let old = observer.down.get();
                if (old & bit != 0) == down {
                    return;
                }
                observer.down.set(old ^ bit);
                Some((Button(usage - 1), down))
            }
            (1, 0x30 | 0x31) if read() != 0 => None,
            _ => return,
        };
        // The callback may itself drop the observer.
        let callback = observer.callback.clone();
        callback(change, ticks);
    });
}

impl MouseInput {
    /// Reports button transitions, and with `motion` also movement (`None`), in the same Mach ticks as
    /// RawEvent::timestamp on Apple Silicon. Movement wakes the main thread for every report of the mouse.
    pub fn watch(
        info: &DeviceInfo,
        motion: bool,
        callback: impl Fn(Option<(Button, bool)>, u64) + 'static,
    ) -> Option<Self> {
        MainThreadMarker::new()?;
        let run_loop = CFRunLoop::main()?;
        // SAFETY: reads a constant string of the framework.
        let mode = unsafe { kCFRunLoopCommonModes }?;
        let device = rawhid::mouse_device(info)?;
        let p = cf::ptr(&*device);
        let matching = elements(motion);
        let observer = Box::new(Observer { callback: Rc::new(callback), down: Cell::new(0) });
        let context = std::ptr::from_ref(&*observer).cast_mut().cast();
        // SAFETY: option 0 shares the device. The array contains HID element dictionaries. The
        // boxed observer stays alive until Drop unregisters the callback on this same thread.
        unsafe {
            if ffi::IOHIDDeviceOpen(p, 0) != 0 {
                return None;
            }
            ffi::IOHIDDeviceSetInputValueMatchingMultiple(p, cf::ptr(&*matching));
            ffi::IOHIDDeviceRegisterInputValueCallback(p, Some(input), context);
            ffi::IOHIDDeviceScheduleWithRunLoop(p, cf::ptr(&*run_loop), mode);
        }
        Some(Self { device, run_loop, _context: observer })
    }
}

impl Drop for MouseInput {
    fn drop(&mut self) {
        let p = cf::ptr(&*self.device);
        // SAFETY: this observer cannot move to another thread. Stop callbacks before freeing their context.
        unsafe {
            if let Some(mode) = kCFRunLoopCommonModes {
                ffi::IOHIDDeviceUnscheduleFromRunLoop(p, cf::ptr(&*self.run_loop), mode);
            }
            ffi::IOHIDDeviceRegisterInputValueCallback(p, None, std::ptr::null_mut());
            ffi::IOHIDDeviceClose(p, 0);
        }
    }
}
