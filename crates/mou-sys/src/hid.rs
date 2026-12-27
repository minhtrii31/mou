//! Mice and trackpads as the HID system sees them, and their pointer settings.

use crate::cf;
use crate::ffi::{self, IOObject};
use crate::guard::guard;
use crate::private::private_fn;
use mou_core::types::{DeviceId, DeviceInfo, DeviceKind};
use objc2_core_foundation::{
    CFArray, CFNumber, CFRetained, CFRunLoop, CFRunLoopSource, CFString, CFType, kCFRunLoopCommonModes,
};
use std::ffi::c_void;

mod input;
pub use input::MouseInput;

private_fn!(fn create_client = c"IOHIDEventSystemClientCreate" (ffi::Ref) -> ffi::Ref);

const APPLE: [u32; 2] = [0x05ac, 0x004c];
/// Magic Mouse 1, 2, and the USB-C model. It declares itself as a touch device, but it is a mouse.
const MAGIC_MICE: [u32; 3] = [0x030d, 0x0269, 0x0323];

/// One pointing service. A device with several interfaces can have more than one.
struct Service {
    id: DeviceId,
    service: CFRetained<CFType>,
    info: DeviceInfo,
}

/// The pointing devices that are connected.
#[derive(Default)]
pub struct Devices {
    // Dropping the client would end the connection of its services.
    client: Option<CFRetained<CFType>>,
    services: Vec<Service>,
    /// False if pointer settings cannot be changed on this macOS.
    complete: bool,
}

/// A pointer setting of a device. The unit is the one macOS uses: 65536 means 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Property {
    /// Counts per inch the pointer math assumes. Smaller means a faster pointer.
    Resolution,
    Acceleration,
    /// 1 turns the acceleration curve off.
    Linear,
}

impl Property {
    pub const ALL: [Self; 3] = [Self::Resolution, Self::Linear, Self::Acceleration];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Resolution => "resolution",
            Self::Acceleration => "acceleration",
            Self::Linear => "linear",
        }
    }
}

fn number(service: &CFType, key: &str) -> Option<i64> {
    cf::to_i64(&*property(service, key)?)
}

fn text(service: &CFType, key: &str) -> Option<String> {
    cf::to_text(&*property(service, key)?).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn property(service: &CFType, key: &str) -> Option<CFRetained<CFType>> {
    let key = CFString::from_str(key);
    // SAFETY: `service` is a HID service client, and a "Copy" function returns an owned object.
    unsafe { cf::owned(ffi::IOHIDServiceClientCopyProperty(cf::ptr(service), &key)) }
}

fn conforms(service: &CFType, page: u32, usage: u32) -> bool {
    // SAFETY: `service` is a HID service client.
    unsafe { ffi::IOHIDServiceClientConformsTo(cf::ptr(service), page, usage) != 0 }
}

impl Devices {
    /// Lists the connected mice and trackpads.
    pub fn scan() -> Self {
        let private = create_client();
        // SAFETY: both functions take an allocator, where null means the default, and return an owned object.
        let client = unsafe {
            match private {
                Some(create) => cf::owned(create(std::ptr::null())),
                None => cf::owned(ffi::IOHIDEventSystemClientCreateSimpleClient(std::ptr::null())),
            }
        };
        let Some(client) = client else { return Self::default() };
        // SAFETY: `client` is valid, and a "Copy" function returns an owned object.
        let list = unsafe { cf::owned(ffi::IOHIDEventSystemClientCopyServices(cf::ptr(&*client))) };
        let services = list
            .and_then(|l| l.downcast::<CFArray>().ok())
            // SAFETY: the array holds HID service clients, which are CoreFoundation objects.
            .map(|l| unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(l) })
            .map(|l| l.iter().filter_map(|s| Self::service(&s)).collect())
            .unwrap_or_default();
        Self { client: Some(client), services, complete: private.is_some() }
    }

    fn service(s: &CFRetained<CFType>) -> Option<Service> {
        const GENERIC: u32 = 1;
        const POINTER: u32 = 1;
        const MOUSE: u32 = 2;
        const DIGITIZER: u32 = 0x0d;
        const TOUCHPAD: u32 = 5;
        // What macOS calls the acceleration setting that only trackpads follow.
        const TRACKPAD_ACCELERATION: &str = "HIDTrackpadAcceleration";
        if !conforms(s, GENERIC, MOUSE) && !conforms(s, GENERIC, POINTER) {
            return None;
        }
        // SAFETY: `s` is a HID service client; a "Get" function returns a borrowed object.
        let id = unsafe { cf::shared(ffi::IOHIDServiceClientGetRegistryID(cf::ptr(&**s))) }?;
        let id = DeviceId(cf::to_i64(&id)? as u64);
        let vendor = number(s, "VendorID").unwrap_or(0) as u32;
        let product = number(s, "ProductID").unwrap_or(0) as u32;
        let name = text(s, "Product");
        let is_magic_mouse = (APPLE.contains(&vendor) && MAGIC_MICE.contains(&product))
            || name.as_deref().is_some_and(|n| n.contains("Magic Mouse"));
        let is_trackpad = conforms(s, DIGITIZER, TOUCHPAD)
            || text(s, "HIDPointerAccelerationType").as_deref() == Some(TRACKPAD_ACCELERATION);
        let kind = if is_trackpad && !is_magic_mouse { DeviceKind::Trackpad } else { DeviceKind::Mouse };
        let name = name.unwrap_or_else(|| format!("Unnamed {} {vendor:04x}:{product:04x}", kind.name()));
        let info = DeviceInfo {
            kind,
            vendor,
            product,
            name,
            serial: text(s, "SerialNumber"),
            location: number(s, "LocationID").map(|l| l as u64),
            transport: text(s, "Transport").unwrap_or_default(),
            buttons: number(s, "HIDPointerButtonCount").and_then(|n| u32::try_from(n).ok()),
        };
        Some(Service { id, service: s.clone(), info })
    }

    pub fn list(&self) -> impl Iterator<Item = (DeviceId, &DeviceInfo)> {
        self.services.iter().map(|s| (s.id, &s.info))
    }

    pub fn is_connected(&self) -> bool {
        self.client.is_some()
    }

    /// Whether pointer settings can be changed.
    pub fn can_change_pointer(&self) -> bool {
        self.complete
    }

    fn find(&self, id: DeviceId) -> Option<&Service> {
        self.services.iter().find(|s| s.id == id)
    }

    fn key(service: &CFType, p: Property) -> String {
        match p {
            Property::Resolution => "HIDPointerResolution".into(),
            Property::Linear => "HIDUseLinearScalingMouseAcceleration".into(),
            // The device says which of several acceleration settings it follows.
            Property::Acceleration => {
                text(service, "HIDPointerAccelerationType").unwrap_or_else(|| "HIDMouseAcceleration".into())
            }
        }
    }

    pub fn get(&self, id: DeviceId, p: Property) -> Option<i64> {
        let s = &self.find(id)?.service;
        match (number(s, &Self::key(s, p)), p) {
            (None, Property::Linear) if self.complete => Some(0),
            (v, _) => v,
        }
    }

    /// Returns whether the device accepted the value.
    pub fn set(&self, id: DeviceId, p: Property, value: i64) -> bool {
        let Some(s) = self.find(id) else { return false };
        let key = CFString::from_str(&Self::key(&s.service, p));
        let value = CFNumber::new_i64(value);
        // SAFETY: the service is valid, and the value is a CFNumber, as these properties expect.
        unsafe { ffi::IOHIDServiceClientSetProperty(cf::ptr(&*s.service), &key, cf::ptr(&*value)) != 0 }
    }
}

/// The acceleration that macOS gives to every new mouse.
pub fn system_acceleration() -> Option<i64> {
    // SAFETY: the name is a valid string; the dictionary is consumed by the call that uses it.
    let service =
        unsafe { ffi::IOServiceGetMatchingService(0, ffi::IOServiceMatching(c"IOHIDSystem".as_ptr())) };
    if service == 0 {
        return None;
    }
    const PARAMETERS: u32 = 1;
    let mut connect: IOObject = 0;
    // SAFETY: `service` is valid and released once; `connect` is a valid out pointer.
    let opened = unsafe {
        let r = ffi::IOServiceOpen(service, ffi::mach_task_self_, PARAMETERS, &raw mut connect);
        ffi::IOObjectRelease(service);
        r == 0
    };
    if !opened {
        return None;
    }
    let mut value = std::ptr::null();
    // SAFETY: `connect` is open; on success `value` is an owned object. The connection is closed once.
    let value = unsafe {
        let r = ffi::IOHIDCopyCFTypeParameter(
            connect,
            &CFString::from_str("HIDMouseAcceleration"),
            &raw mut value,
        );
        ffi::IOServiceClose(connect);
        if r == 0 { cf::owned(value) } else { None }
    }?;
    cf::to_i64(&value)
}

type Changed = Box<dyn Fn()>;

/// Tells when a HID device appears or disappears.
pub struct Watcher {
    port: *mut c_void,
    source: CFRetained<CFRunLoopSource>,
    iterators: [IOObject; 2],
    _callback: Box<Changed>,
}

fn drain(iterator: IOObject) {
    loop {
        // SAFETY: `iterator` is a valid iterator; every object it returns is released once.
        unsafe {
            let o = ffi::IOIteratorNext(iterator);
            if o == 0 {
                return;
            }
            ffi::IOObjectRelease(o);
        }
    }
}

unsafe extern "C" fn changed(context: *mut c_void, iterator: IOObject) {
    guard((), || {
        // The next notification only comes after the iterator is empty.
        drain(iterator);
        // SAFETY: `context` is the box owned by the `Watcher`, which removes the source before freeing it.
        let f = unsafe { &*context.cast::<Changed>() };
        f();
    });
}

impl Watcher {
    /// Watches from the current thread's run loop.
    pub fn new(callback: impl Fn() + 'static) -> Option<Self> {
        let callback: Box<Changed> = Box::new(Box::new(callback));
        // SAFETY: 0 is the default main port.
        let port = unsafe { ffi::IONotificationPortCreate(0) };
        if port.is_null() {
            return None;
        }
        // SAFETY: the port is valid; the source belongs to it, so it gets its own reference.
        let source = unsafe { cf::shared(ffi::IONotificationPortGetRunLoopSource(port)) }?;
        let source = source.downcast::<CFRunLoopSource>().ok()?;
        let run_loop = CFRunLoop::current()?;
        // SAFETY: reads a constant string of the framework.
        run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        let mut iterators = [0; 2];
        for (kind, it) in [c"IOServiceFirstMatch", c"IOServiceTerminate"].into_iter().zip(&mut iterators) {
            // SAFETY: all strings are valid, the dictionary is consumed by the call, and the context lives
            // until `drop`.
            let r = unsafe {
                ffi::IOServiceAddMatchingNotification(
                    port,
                    kind.as_ptr(),
                    ffi::IOServiceMatching(c"IOHIDEventService".as_ptr()),
                    changed,
                    std::ptr::from_ref(&*callback).cast_mut().cast(),
                    it,
                )
            };
            if r == 0 {
                drain(*it);
            }
        }
        Some(Self { port, source, iterators, _callback: callback })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.source.invalidate();
        // SAFETY: the port and iterators were created by `new` and are released once.
        unsafe {
            for it in self.iterators.into_iter().filter(|i| *i != 0) {
                ffi::IOObjectRelease(it);
            }
            ffi::IONotificationPortDestroy(self.port);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_devices_without_changing_them() {
        let d = Devices::scan();
        assert!(d.is_connected());
        for (id, info) in d.list() {
            println!("{id:?} {info:?}");
            for p in Property::ALL {
                println!("  {} = {:?}", p.name(), d.get(id, p));
            }
        }
        println!("system acceleration: {:?}", system_acceleration());
    }
}
