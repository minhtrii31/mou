//! C declarations that the `objc2` crates do not cover. Signatures follow the public headers.

#![allow(non_upper_case_globals)]

use objc2_core_foundation::{CFDictionary, CFString, CGPoint, CGSize};
use std::ffi::{c_char, c_void};

pub type Ref = *const c_void;
pub type IOReturn = i32;
/// `io_object_t`, a Mach port name.
pub type IOObject = u32;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    pub fn IOHIDEventSystemClientCreateSimpleClient(allocator: Ref) -> Ref;
    pub fn IOHIDEventSystemClientCopyServices(client: Ref) -> Ref;
    pub fn IOHIDServiceClientCopyProperty(service: Ref, key: &CFString) -> Ref;
    pub fn IOHIDServiceClientSetProperty(service: Ref, key: &CFString, value: Ref) -> u8;
    pub fn IOHIDServiceClientConformsTo(service: Ref, page: u32, usage: u32) -> u8;
    pub fn IOHIDServiceClientGetRegistryID(service: Ref) -> Ref;

    pub fn IOHIDDeviceCreate(allocator: Ref, service: IOObject) -> Ref;
    pub fn IOHIDDeviceConformsTo(device: Ref, page: u32, usage: u32) -> u8;
    pub fn IOHIDDeviceOpen(device: Ref, options: u32) -> IOReturn;
    pub fn IOHIDDeviceClose(device: Ref, options: u32) -> IOReturn;
    pub fn IOHIDDeviceSetInputValueMatchingMultiple(device: Ref, matching: Ref);
    pub fn IOHIDDeviceRegisterInputValueCallback(
        device: Ref,
        callback: Option<unsafe extern "C" fn(*mut c_void, IOReturn, *mut c_void, Ref)>,
        context: *mut c_void,
    );
    pub fn IOHIDValueGetElement(value: Ref) -> Ref;
    pub fn IOHIDValueGetTimeStamp(value: Ref) -> u64;
    pub fn IOHIDValueGetIntegerValue(value: Ref) -> isize;
    pub fn IOHIDElementGetUsagePage(element: Ref) -> u32;
    pub fn IOHIDElementGetUsage(element: Ref) -> u32;
    pub fn IOHIDDeviceSetReport(
        device: Ref,
        kind: u32,
        id: isize,
        report: *const u8,
        length: isize,
    ) -> IOReturn;
    pub fn IOHIDDeviceRegisterInputReportCallback(
        device: Ref,
        report: *mut u8,
        length: isize,
        callback: Option<unsafe extern "C" fn(*mut c_void, IOReturn, *mut c_void, u32, u32, *mut u8, isize)>,
        context: *mut c_void,
    );
    pub fn IOHIDDeviceRegisterRemovalCallback(
        device: Ref,
        callback: Option<unsafe extern "C" fn(*mut c_void, IOReturn, *mut c_void)>,
        context: *mut c_void,
    );
    pub fn IOHIDDeviceScheduleWithRunLoop(device: Ref, run_loop: Ref, mode: &CFString);
    pub fn IOHIDDeviceUnscheduleFromRunLoop(device: Ref, run_loop: Ref, mode: &CFString);

    pub fn IOHIDCheckAccess(request: u32) -> u32;
    pub fn IOHIDCopyCFTypeParameter(connect: IOObject, key: &CFString, value: *mut Ref) -> IOReturn;

    pub fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    pub fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> IOObject;
    pub fn IOServiceGetMatchingServices(
        main_port: u32,
        matching: *mut c_void,
        iterator: *mut IOObject,
    ) -> IOReturn;
    pub fn IOServiceOpen(service: IOObject, task: u32, kind: u32, connect: *mut IOObject) -> IOReturn;
    pub fn IOServiceClose(connect: IOObject) -> IOReturn;
    pub fn IOIteratorNext(iterator: IOObject) -> IOObject;
    pub fn IOObjectRelease(object: IOObject) -> IOReturn;
    pub fn IORegistryEntryCreateCFProperty(
        entry: IOObject,
        key: &CFString,
        allocator: Ref,
        options: u32,
    ) -> Ref;
    pub fn IONotificationPortCreate(main_port: u32) -> *mut c_void;
    pub fn IONotificationPortDestroy(port: *mut c_void);
    pub fn IONotificationPortGetRunLoopSource(port: *mut c_void) -> Ref;
    pub fn IOServiceAddMatchingNotification(
        port: *mut c_void,
        kind: *const c_char,
        matching: *mut c_void,
        callback: unsafe extern "C" fn(*mut c_void, IOObject),
        context: *mut c_void,
        iterator: *mut IOObject,
    ) -> IOReturn;
}

unsafe extern "C" {
    pub static mach_task_self_: u32;
    pub fn clock_gettime_nsec_np(clock: u32) -> u64;
    pub fn mach_timebase_info(info: *mut Timebase) -> i32;
}

/// Converts Mach time units to nanoseconds: multiply by `numer`, divide by `denom`.
#[repr(C)]
#[derive(Default)]
pub struct Timebase {
    pub numer: u32,
    pub denom: u32,
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    pub fn AXIsProcessTrusted() -> u8;
    pub fn AXIsProcessTrustedWithOptions(options: Option<&CFDictionary>) -> u8;
    pub fn AXUIElementCreateSystemWide() -> Ref;
    pub fn AXUIElementCreateApplication(pid: i32) -> Ref;
    pub fn AXUIElementCopyElementAtPosition(element: Ref, x: f32, y: f32, out: *mut Ref) -> i32;
    pub fn AXUIElementCopyAttributeValue(element: Ref, attribute: &CFString, value: *mut Ref) -> i32;
    pub fn AXUIElementSetAttributeValue(element: Ref, attribute: &CFString, value: Ref) -> i32;
    pub fn AXUIElementCopyActionNames(element: Ref, names: *mut Ref) -> i32;
    pub fn AXUIElementPerformAction(element: Ref, action: &CFString) -> i32;
    pub fn AXUIElementSetMessagingTimeout(element: Ref, seconds: f32) -> i32;
    pub fn AXUIElementGetTypeID() -> usize;
    pub fn AXValueCreate(kind: u32, value: *const c_void) -> Ref;
    pub fn AXValueGetValue(value: Ref, kind: u32, out: *mut c_void) -> u8;
    pub fn AXValueGetTypeID() -> usize;
}

pub const AX_POINT: u32 = 1;
pub const AX_SIZE: u32 = 2;
const _: () = assert!(size_of::<CGPoint>() == 16 && size_of::<CGSize>() == 16);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventHotKeyID {
    pub signature: u32,
    pub id: u32,
}

#[repr(C)]
pub struct EventTypeSpec {
    pub class: u32,
    pub kind: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    pub fn GetApplicationEventTarget() -> *mut c_void;
    pub fn InstallEventHandler(
        target: *mut c_void,
        handler: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
        count: usize,
        types: *const EventTypeSpec,
        context: *mut c_void,
        out: *mut *mut c_void,
    ) -> i32;
    pub fn RemoveEventHandler(handler: *mut c_void) -> i32;
    pub fn RegisterEventHotKey(
        code: u32,
        modifiers: u32,
        id: EventHotKeyID,
        target: *mut c_void,
        options: u32,
        out: *mut *mut c_void,
    ) -> i32;
    pub fn UnregisterEventHotKey(hotkey: *mut c_void) -> i32;
    pub fn GetEventParameter(
        event: *mut c_void,
        name: u32,
        kind: u32,
        actual_kind: *mut u32,
        size: usize,
        actual_size: *mut usize,
        data: *mut c_void,
    ) -> i32;

    pub fn TISCopyCurrentKeyboardLayoutInputSource() -> Ref;
    pub fn TISGetInputSourceProperty(source: Ref, key: Ref) -> Ref;
    pub static kTISPropertyUnicodeKeyLayoutData: Ref;
    pub fn LMGetKbdType() -> u8;
    pub fn UCKeyTranslate(
        layout: *const c_void,
        code: u16,
        action: u16,
        modifiers: u32,
        keyboard: u32,
        options: u32,
        dead_state: *mut u32,
        capacity: usize,
        length: *mut usize,
        text: *mut u16,
    ) -> i32;
}
