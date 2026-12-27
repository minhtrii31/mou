//! HID device discovery and a direct connection for devices that declare HID++.

use crate::cf;
use crate::ffi::{self, IOObject};
use crate::guard::guard;
use crate::runloop;
use crate::time;
use mou_core::hidpp::{Error, LONG_REPORT, SHORT_REPORT, Transport, VENDOR};
use mou_core::types::{DeviceInfo, DeviceKind, Ns};
use objc2_core_foundation::{CFData, CFRetained, CFRunLoop, CFString, CFType, kCFRunLoopDefaultMode};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;

/// A HID interface that speaks HID++ according to its own description.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    /// Registry ID.
    pub id: u64,
    pub product: u32,
    pub location: Option<u64>,
    pub serial: Option<String>,
    pub name: String,
    pub has_short_report: bool,
}

/// Report IDs that a HID report descriptor declares.
fn report_ids(descriptor: &[u8]) -> Vec<u8> {
    const REPORT_ID: u8 = 0x84;
    const LONG_ITEM: u8 = 0xfe;
    let mut out = Vec::new();
    let mut i = 0;
    while i < descriptor.len() {
        let head = descriptor[i];
        if head == LONG_ITEM {
            i += 3 + usize::from(descriptor.get(i + 1).copied().unwrap_or(0));
            continue;
        }
        let size = [0, 1, 2, 4][usize::from(head & 3)];
        if head & 0xfc == REPORT_ID
            && size > 0
            && let Some(id) = descriptor.get(i + 1)
        {
            out.push(*id);
        }
        i += 1 + size;
    }
    out
}

struct Service(IOObject);

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: owned by this value and released once.
        unsafe { ffi::IOObjectRelease(self.0) };
    }
}

impl Service {
    fn property(&self, key: &str) -> Option<CFRetained<CFType>> {
        // SAFETY: the entry is valid; a "Create" function returns an owned object.
        unsafe {
            cf::owned(ffi::IORegistryEntryCreateCFProperty(
                self.0,
                &CFString::from_str(key),
                std::ptr::null(),
                0,
            ))
        }
    }

    fn number(&self, key: &str) -> Option<i64> {
        cf::to_i64(&*self.property(key)?)
    }

    fn registry_id(&self) -> u64 {
        unsafe extern "C" {
            fn IORegistryEntryGetRegistryEntryID(entry: IOObject, id: *mut u64) -> i32;
        }
        let mut id = 0;
        // SAFETY: the entry is valid and `id` is a valid out parameter.
        unsafe { IORegistryEntryGetRegistryEntryID(self.0, &raw mut id) };
        id
    }

    fn interface(&self) -> Option<Interface> {
        if self.number("VendorID")? as u32 != VENDOR {
            return None;
        }
        let descriptor = self.property("ReportDescriptor")?.downcast::<CFData>().ok()?.to_vec();
        let ids = report_ids(&descriptor);
        let text = |key| self.property(key).and_then(|v| cf::to_text(&v)).filter(|s| !s.is_empty());
        ids.contains(&LONG_REPORT).then(|| Interface {
            id: self.registry_id(),
            product: self.number("ProductID").unwrap_or(0) as u32,
            location: self.number("LocationID").map(|l| l as u64),
            serial: text("SerialNumber"),
            name: text("Product").unwrap_or_else(|| "Logitech device".into()),
            has_short_report: ids.contains(&SHORT_REPORT),
        })
    }
}

fn services() -> Vec<Service> {
    let mut iterator = 0;
    // SAFETY: the name is valid, the dictionary is consumed by the call, and `iterator` is an out parameter.
    let r = unsafe {
        ffi::IOServiceGetMatchingServices(
            0,
            ffi::IOServiceMatching(c"IOHIDDevice".as_ptr()),
            &raw mut iterator,
        )
    };
    if r != 0 {
        return Vec::new();
    }
    let iterator = Service(iterator);
    // SAFETY: the iterator is valid; every object it returns is owned by a `Service`.
    std::iter::from_fn(|| Some(unsafe { ffi::IOIteratorNext(iterator.0) }).filter(|o| *o != 0).map(Service))
        .collect()
}

/// Only one mouse interface may match the pointing service. Never open a sibling keyboard or trackpad.
pub(crate) fn mouse_device(info: &DeviceInfo) -> Option<CFRetained<CFType>> {
    if info.kind != DeviceKind::Mouse {
        return None;
    }
    let mut matches = services().into_iter().filter(|s| {
        s.number("PrimaryUsagePage") == Some(1)
            && s.number("PrimaryUsage") == Some(2)
            && s.number("VendorID") == Some(info.vendor.into())
            && s.number("ProductID") == Some(info.product.into())
            && s.number("LocationID").map(|v| v as u64) == info.location
    });
    let service = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    // SAFETY: the service is valid and the created device is owned. Digitizer usage 5 is a touchpad.
    unsafe {
        let device = cf::owned(ffi::IOHIDDeviceCreate(std::ptr::null(), service.0))?;
        (ffi::IOHIDDeviceConformsTo(cf::ptr(&*device), 0x0d, 5) == 0).then_some(device)
    }
}

/// Logitech interfaces that declare HID++ reports. Only reads what the system already knows.
pub fn interfaces() -> Vec<Interface> {
    services().iter().filter_map(Service::interface).collect()
}

struct Inbox {
    reports: RefCell<VecDeque<Vec<u8>>>,
    gone: Cell<bool>,
}

/// An open interface. It belongs to the thread that opened it.
pub struct Connection {
    device: CFRetained<CFType>,
    run_loop: CFRetained<CFRunLoop>,
    inbox: Box<Inbox>,
    // macOS writes incoming reports here.
    buffer: Box<[u8; 64]>,
    has_short_report: bool,
}

unsafe extern "C" fn received(
    context: *mut c_void,
    result: i32,
    _: *mut c_void,
    _: u32,
    _: u32,
    report: *mut u8,
    length: isize,
) {
    guard((), || {
        if result != 0 || length <= 0 {
            return;
        }
        // SAFETY: `context` is the inbox of a `Connection`, and `report` has `length` bytes.
        let (inbox, data) =
            unsafe { (&*context.cast::<Inbox>(), std::slice::from_raw_parts(report, length as usize)) };
        let mut reports = inbox.reports.borrow_mut();
        if reports.len() < 256 {
            reports.push_back(data.to_vec());
        }
    });
}

unsafe extern "C" fn removed(context: *mut c_void, _: i32, _: *mut c_void) {
    // SAFETY: `context` is the inbox of a `Connection`.
    guard((), || unsafe { &*context.cast::<Inbox>() }.gone.set(true));
}

impl Connection {
    pub fn open(i: &Interface) -> Result<Self, Error> {
        let service = services()
            .into_iter()
            .find(|s| s.registry_id() == i.id)
            .ok_or_else(|| Error::Closed("the device is gone".into()))?;
        // SAFETY: the service is valid; a "Create" function returns an owned object.
        let device = unsafe { cf::owned(ffi::IOHIDDeviceCreate(std::ptr::null(), service.0)) }
            .ok_or_else(|| Error::Closed("macOS gave no access".into()))?;
        const SHARED: u32 = 0;
        // SAFETY: the device is valid. Option 0 keeps it usable for everything else.
        let r = unsafe { ffi::IOHIDDeviceOpen(cf::ptr(&*device), SHARED) };
        if r != 0 {
            return Err(Error::Closed(format!("macOS refused to open it (0x{r:08x})")));
        }
        let run_loop = CFRunLoop::current().ok_or_else(|| Error::Closed("no run loop".into()))?;
        let mut c = Self {
            device,
            run_loop,
            inbox: Box::new(Inbox { reports: RefCell::default(), gone: Cell::new(false) }),
            buffer: Box::new([0; 64]),
            has_short_report: i.has_short_report,
        };
        let context = std::ptr::from_ref(&*c.inbox).cast_mut().cast();
        let p = cf::ptr(&*c.device);
        // SAFETY: the buffer and the inbox stay at their addresses until `drop` has removed the callbacks.
        unsafe {
            ffi::IOHIDDeviceRegisterInputReportCallback(
                p,
                c.buffer.as_mut_ptr(),
                c.buffer.len() as isize,
                Some(received),
                context,
            );
            ffi::IOHIDDeviceRegisterRemovalCallback(p, Some(removed), context);
            if let Some(mode) = kCFRunLoopDefaultMode {
                ffi::IOHIDDeviceScheduleWithRunLoop(p, cf::ptr(&*c.run_loop), mode);
            }
        }
        Ok(c)
    }
}

impl Transport for Connection {
    fn has_short_report(&self) -> bool {
        self.has_short_report
    }

    fn send(&mut self, report: &[u8]) -> Result<(), Error> {
        if self.inbox.gone.get() {
            return Err(Error::Closed("the device is gone".into()));
        }
        const OUTPUT: u32 = 1;
        // SAFETY: the device is open, and the pointer and length describe `report`.
        let r = unsafe {
            ffi::IOHIDDeviceSetReport(
                cf::ptr(&*self.device),
                OUTPUT,
                isize::from(report[0]),
                report.as_ptr(),
                report.len() as isize,
            )
        };
        if r == 0 { Ok(()) } else { Err(Error::Closed(format!("writing failed (0x{r:08x})"))) }
    }

    fn receive(&mut self, timeout: Ns) -> Result<Option<Vec<u8>>, Error> {
        let end = time::now() + timeout;
        loop {
            if let Some(r) = self.inbox.reports.borrow_mut().pop_front() {
                return Ok(Some(r));
            }
            if self.inbox.gone.get() {
                return Err(Error::Closed("the device is gone".into()));
            }
            let now = time::now();
            if now >= end {
                return Ok(None);
            }
            runloop::run_for(end - now);
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let p = cf::ptr(&*self.device);
        // SAFETY: undoes what `open` did, in reverse order, on the same thread.
        unsafe {
            if let Some(mode) = kCFRunLoopDefaultMode {
                ffi::IOHIDDeviceUnscheduleFromRunLoop(p, cf::ptr(&*self.run_loop), mode);
            }
            ffi::IOHIDDeviceRegisterInputReportCallback(
                p,
                self.buffer.as_mut_ptr(),
                self.buffer.len() as isize,
                None,
                std::ptr::null_mut(),
            );
            ffi::IOHIDDeviceRegisterRemovalCallback(p, None, std::ptr::null_mut());
            ffi::IOHIDDeviceClose(p, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_report_ids() {
        // Usage page (vendor), usage, collection, report ID 0x10, 0x11, end; plus a long item to skip.
        let d =
            [0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x10, 0xfe, 2, 0, 0x85, 0x99, 0x85, 0x11, 0xc0];
        assert_eq!(report_ids(&d), [0x10, 0x11]);
        assert!(report_ids(&[0x85]).is_empty());
    }

    #[test]
    fn listing_opens_nothing() {
        for i in interfaces() {
            println!("{i:?}");
        }
    }
}
