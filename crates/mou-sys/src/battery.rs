//! Battery levels: from the system's own records, and from Bluetooth devices with the standard battery
//! service.

use crate::cf;
use crate::ffi;
use crate::guard::guard;
use mou_core::types::DeviceInfo;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_core_bluetooth::{
    CBCentralManager, CBCentralManagerDelegate, CBCharacteristic, CBManagerState, CBPeripheral,
    CBPeripheralDelegate, CBService, CBUUID,
};
use objc2_core_foundation::CFString;
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol, NSString};
use std::cell::RefCell;

/// The level macOS itself knows, as for Magic Mouse and some Bluetooth mice.
pub fn from_system(d: &DeviceInfo) -> Option<u8> {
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
        return None;
    }
    let mut found = None;
    loop {
        // SAFETY: the iterator is valid; every object it returns is released below.
        let entry = unsafe { ffi::IOIteratorNext(iterator) };
        if entry == 0 {
            break;
        }
        let number = |key: &str| {
            // SAFETY: the entry is valid; a "Create" function returns an owned object.
            let v = unsafe {
                cf::owned(ffi::IORegistryEntryCreateCFProperty(
                    entry,
                    &CFString::from_str(key),
                    std::ptr::null(),
                    0,
                ))
            };
            v.and_then(|v| cf::to_i64(&v))
        };
        if number("VendorID") == Some(d.vendor.into())
            && number("ProductID") == Some(d.product.into())
            && number("LocationID").map(|l| l as u64) == d.location
        {
            found = found.or_else(|| number("BatteryPercent").and_then(|p| u8::try_from(p).ok()));
        }
        // SAFETY: owned by this loop and released once.
        unsafe { ffi::IOObjectRelease(entry) };
    }
    // SAFETY: owned by this function and released once.
    unsafe { ffi::IOObjectRelease(iterator) };
    found.filter(|p| *p <= 100)
}

type OnLevel = Box<dyn Fn(&str, u8)>;

struct Ivars {
    on_level: OnLevel,
    central: RefCell<Option<Retained<CBCentralManager>>>,
    // A peripheral is only connected as long as someone keeps it.
    peripherals: RefCell<Vec<Retained<CBPeripheral>>>,
}

const BATTERY_SERVICE: &str = "180F";
const BATTERY_LEVEL: &str = "2A19";

fn uuid(s: &str) -> Retained<CBUUID> {
    // SAFETY: the text is a valid 16-bit identifier.
    unsafe { CBUUID::UUIDWithString(&NSString::from_str(s)) }
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "MouBatteryReader"]
    #[ivars = Ivars]
    struct Delegate;

    // SAFETY: NSObjectProtocol has no rules to follow.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the methods have the signatures of the protocol.
    unsafe impl CBCentralManagerDelegate for Delegate {
        #[unsafe(method(centralManagerDidUpdateState:))]
        fn did_update_state(&self, central: &CBCentralManager) {
            guard((), || self.find(central));
        }

        #[unsafe(method(centralManager:didConnectPeripheral:))]
        fn did_connect(&self, _: &CBCentralManager, p: &CBPeripheral) {
            guard((), || {
                // SAFETY: a valid peripheral and a list of valid identifiers.
                unsafe { p.discoverServices(Some(&NSArray::from_retained_slice(&[uuid(BATTERY_SERVICE)]))) };
            });
        }
    }

    // SAFETY: the methods have the signatures of the protocol.
    unsafe impl CBPeripheralDelegate for Delegate {
        #[unsafe(method(peripheral:didDiscoverServices:))]
        fn did_discover_services(&self, p: &CBPeripheral, _: Option<&NSError>) {
            guard((), || {
                // SAFETY: only reads, and asks for the battery level of each service that was found.
                unsafe {
                    for s in p.services().iter().flat_map(|s| s.iter()) {
                        let wanted = NSArray::from_retained_slice(&[uuid(BATTERY_LEVEL)]);
                        p.discoverCharacteristics_forService(Some(&wanted), &s);
                    }
                }
            });
        }

        #[unsafe(method(peripheral:didDiscoverCharacteristicsForService:error:))]
        fn did_discover_characteristics(&self, p: &CBPeripheral, s: &CBService, _: Option<&NSError>) {
            guard((), || {
                // SAFETY: reads the value and asks to be told about changes.
                unsafe {
                    for c in s.characteristics().iter().flat_map(|c| c.iter()) {
                        p.readValueForCharacteristic(&c);
                        p.setNotifyValue_forCharacteristic(true, &c);
                    }
                }
            });
        }

        #[unsafe(method(peripheral:didUpdateValueForCharacteristic:error:))]
        fn did_update_value(&self, p: &CBPeripheral, c: &CBCharacteristic, e: Option<&NSError>) {
            guard((), || {
                // SAFETY: only reads.
                let (value, name) = unsafe { (c.value(), p.name()) };
                if let (None, Some(value), Some(name)) = (e, value, name)
                    && let Some(level) = value.to_vec().first().filter(|l| **l <= 100)
                {
                    (self.ivars().on_level)(&name.to_string(), *level);
                }
            });
        }
    }
);

impl Delegate {
    fn find(&self, central: &CBCentralManager) {
        // SAFETY: the manager is valid; only devices that are already connected are used.
        unsafe {
            if central.state() != CBManagerState::PoweredOn {
                return;
            }
            let found =
                central.retrieveConnectedPeripheralsWithServices(&NSArray::from_retained_slice(&[uuid(
                    BATTERY_SERVICE,
                )]));
            let mut keep = self.ivars().peripherals.borrow_mut();
            for p in found
                .iter()
                .filter(|p| !keep.iter().any(|k| k.identifier() == p.identifier()))
                .collect::<Vec<_>>()
            {
                p.setDelegate(Some(ProtocolObject::from_ref(self)));
                central.connectPeripheral_options(&p, None);
                keep.push(p);
            }
        }
    }
}

/// Reads the battery level of connected Bluetooth devices. macOS asks the user for permission first, so
/// this is only created when a Bluetooth mouse is connected and has no other source.
pub struct BluetoothBattery(Retained<Delegate>);

impl BluetoothBattery {
    /// Calls `on_level` on the main thread with a device name and a level in percent.
    pub fn new(_: objc2::MainThreadMarker, on_level: impl Fn(&str, u8) + 'static) -> Self {
        let d = Delegate::alloc().set_ivars(Ivars {
            on_level: Box::new(on_level),
            central: RefCell::new(None),
            peripherals: RefCell::default(),
        });
        // SAFETY: NSObject's `init` has this signature.
        let d: Retained<Delegate> = unsafe { msg_send![super(d), init] };
        // SAFETY: the delegate implements the protocol and outlives the manager; no queue means the main one.
        let central = unsafe {
            CBCentralManager::initWithDelegate_queue(
                CBCentralManager::alloc(),
                Some(ProtocolObject::from_ref(&*d)),
                None,
            )
        };
        *d.ivars().central.borrow_mut() = Some(central);
        Self(d)
    }

    /// Looks for devices that were connected since the last time.
    pub fn refresh(&self) {
        let central = self.0.ivars().central.borrow().clone();
        if let Some(c) = central {
            self.0.find(&c);
        }
    }
}

impl Drop for BluetoothBattery {
    fn drop(&mut self) {
        // Breaks the cycle between the manager and its delegate.
        self.0.ivars().central.borrow_mut().take();
        self.0.ivars().peripherals.borrow_mut().clear();
    }
}
