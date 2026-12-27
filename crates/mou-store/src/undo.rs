//! Changes settings of macOS and of devices, always with the original on record, and puts originals back.

use crate::journal::{HardwareEntry, Identity, Journal};
use mou_core::hidpp::{Error, Session, Transport};
use mou_core::text::t;
use mou_core::tf;
use mou_core::types::DeviceId;
use mou_sys::hid::{Devices, Property};
use mou_sys::rawhid::{Connection, Interface, interfaces};

/// What happened, in words for the user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub restored: Vec<String>,
    /// Could not be restored now.
    pub remaining: Vec<String>,
}

/// The pointer properties of connected devices. [`Devices`] is the real one.
pub trait PointerSettings {
    fn identity(&self, connection: u64) -> Option<Identity>;
    fn get(&self, connection: u64, p: Property) -> Option<i64>;
    fn set(&self, connection: u64, p: Property, value: i64) -> bool;
}

impl PointerSettings for Devices {
    fn identity(&self, connection: u64) -> Option<Identity> {
        self.list().find(|(i, _)| i.0 == connection).map(|(_, d)| d.into())
    }
    fn get(&self, connection: u64, p: Property) -> Option<i64> {
        Self::get(self, DeviceId(connection), p)
    }
    fn set(&self, connection: u64, p: Property, value: i64) -> bool {
        Self::set(self, DeviceId(connection), p, value)
    }
}

/// The value a pointer property has without mou.
pub fn original_pointer(
    journal: &Journal,
    devices: &dyn PointerSettings,
    connection: u64,
    p: Property,
) -> Option<i64> {
    let (current, device) = (devices.get(connection, p)?, devices.identity(connection)?);
    let mine = journal.content().pointer.iter().find(|e| {
        e.connection == connection && e.device == device && e.property == p.name() && e.written == current
    });
    Some(mine.map_or(current, |e| e.original))
}

/// Gives a connected device the wanted pointer settings. `None` means the original value.
pub fn apply_pointer(
    journal: &mut Journal,
    devices: &dyn PointerSettings,
    connection: u64,
    wanted: &[(Property, Option<i64>)],
) -> Result<(), String> {
    let Some(device) = devices.identity(connection) else { return Ok(()) };
    // Writing the resolution makes macOS compute the acceleration again, so all values are read first, and
    // everything after a change is written again. `ALL` has the right order.
    let before = Property::ALL.map(|p| (p, devices.get(connection, p)));
    let mut changed = false;
    for (p, current) in before {
        let Some(current) = current else { continue };
        let mut entries = journal.content().pointer.iter();
        let entry =
            entries.find(|e| e.connection == connection && e.device == device && e.property == p.name());
        let ours = entry.filter(|e| e.written == current).map(|e| e.original);
        let known = entry.is_some();
        let new = wanted.iter().find(|w| w.0 == p).and_then(|w| w.1);
        let target = new.or(ours).unwrap_or(current);
        if new.is_some() {
            journal
                .before_pointer_change(&device, connection, p.name(), current, target)
                .map_err(|e| tf!("the original value cannot be saved, so nothing was changed: {}", e))?;
        }
        if (target != current || changed) && !devices.set(connection, p, target) {
            return Err(tf!("macOS did not accept the {} of {}", setting_name(p.name()), device.name));
        }
        changed |= target != current;
        if new.is_none() && known {
            journal.forget_pointer(connection, p.name()).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// A setting of the journal in words.
pub fn setting_name(s: &str) -> String {
    match s {
        "resolution" => t("pointer speed").into(),
        "acceleration" => t("pointer acceleration").into(),
        "linear" => t("switch for pointer acceleration").into(),
        "dpi" => t("sensor resolution").into(),
        "high-resolution-wheel" => t("high-resolution wheel setting").into(),
        other => match other.strip_prefix("control-") {
            Some(c) => tf!("special button {}", c),
            None => other.into(),
        },
    }
}

/// Restores all pointer settings in the journal.
pub fn restore_pointers(journal: &mut Journal, devices: &dyn PointerSettings) -> Outcome {
    let mut out = Outcome::default();
    let entries = journal.content().pointer.clone();
    let mut connections: Vec<u64> = entries.iter().map(|e| e.connection).collect();
    connections.sort_unstable();
    connections.dedup();
    for c in connections {
        let device = devices.identity(c);
        let mine: Vec<_> = entries.iter().filter(|e| e.connection == c).collect();
        // macOS forgets these values when a device is disconnected.
        let gone = mine.iter().any(|e| device.as_ref() != Some(&e.device));
        let problem = if gone { Ok(()) } else { apply_pointer(journal, devices, c, &[]) };
        for e in mine {
            let what = tf!("{} of {}", setting_name(&e.property), e.device.name);
            let p = Property::ALL.into_iter().find(|p| p.name() == e.property);
            let now = p.and_then(|p| devices.get(c, p));
            if gone {
                out.restored.push(tf!("{} (macOS reset it when it was disconnected)", what));
                if let Err(err) = journal.forget_pointer(c, &e.property) {
                    out.remaining.push(tf!("the record of original settings cannot be updated: {}", err));
                }
            } else if now == Some(e.original) {
                out.restored.push(what);
            } else if problem.is_ok() && now.is_some_and(|n| n != e.written) {
                out.restored.push(tf!("{} (changed by something else, so it was left alone)", what));
            } else {
                out.remaining.push(tf!("{}: macOS did not accept the original value {}", what, e.original));
            }
        }
    }
    out
}

/// Writes one setting of a device by its name in the journal.
pub fn write_hardware<T: Transport>(s: &mut Session<T>, setting: &str, value: u32) -> Result<(), Error> {
    match setting {
        "dpi" => s.set_dpi(value as u16).map(drop),
        "high-resolution-wheel" => s.set_hires(value != 0),
        other => match other.strip_prefix("control-0x").and_then(|h| u16::from_str_radix(h, 16).ok()) {
            Some(c) => s.divert(c, value != 0),
            None => Err(Error::Unsupported),
        },
    }
}

/// Restores all settings stored inside of devices. Nothing else may talk to them at the same time.
pub fn restore_hardware(journal: &mut Journal) -> Outcome {
    let mut out = Outcome::default();
    let entries = journal.content().hardware.clone();
    if entries.is_empty() {
        return out;
    }
    let all = interfaces();
    for e in entries {
        let what = tf!("{} of {}", setting_name(&e.setting), e.device.name);
        match restore_one(&all, &e) {
            Ok(()) => {
                out.restored.push(what);
                if let Err(err) = journal.forget_hardware(&e) {
                    out.remaining.push(tf!("the record of original settings cannot be updated: {}", err));
                }
            }
            Err(why) => out.remaining.push(tf!(
                "{}: {}. It keeps the value {} until it is switched off and on; before mou it was {}.",
                what,
                why,
                e.written,
                e.original
            )),
        }
    }
    out
}

fn restore_one(all: &[Interface], e: &HardwareEntry) -> Result<(), String> {
    let mut why = t("it is not connected").to_string();
    for i in all.iter().filter(|i| i.product == e.device.product) {
        match Connection::open(i) {
            Ok(c) => match Session::open(c, e.slot) {
                Ok(mut s) => match write_hardware(&mut s, &e.setting, e.original) {
                    Ok(()) => return Ok(()),
                    Err(err) => why = err.to_string(),
                },
                Err((_, err)) => why = err.to_string(),
            },
            Err(err) => why = err.to_string(),
        }
    }
    Err(why)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// Behaves like macOS: a new resolution resets the acceleration.
    struct Fake {
        values: RefCell<HashMap<Property, i64>>,
        connected: bool,
    }

    impl Fake {
        fn new() -> Self {
            let v = [(Property::Resolution, 400), (Property::Linear, 0), (Property::Acceleration, 45)];
            Self { values: RefCell::new(v.into()), connected: true }
        }
        fn now(&self) -> [i64; 3] {
            Property::ALL.map(|p| self.values.borrow()[&p])
        }
    }

    impl PointerSettings for Fake {
        fn identity(&self, c: u64) -> Option<Identity> {
            (self.connected && c == 7).then(|| Identity {
                vendor: 1,
                product: 2,
                name: "Mouse".into(),
                serial: None,
                location: None,
            })
        }
        fn get(&self, _: u64, p: Property) -> Option<i64> {
            self.values.borrow().get(&p).copied()
        }
        fn set(&self, _: u64, p: Property, v: i64) -> bool {
            self.values.borrow_mut().insert(p, v);
            if p == Property::Resolution {
                self.values.borrow_mut().insert(Property::Acceleration, 999);
            }
            true
        }
    }

    fn journal(name: &str) -> (std::path::PathBuf, Journal) {
        let f = crate::test_folder(name).join("originals.json");
        let j = Journal::open(&f).0;
        (f, j)
    }

    const FAST: &[(Property, Option<i64>)] =
        &[(Property::Resolution, Some(200)), (Property::Linear, Some(1)), (Property::Acceleration, Some(60))];

    #[test]
    fn originals_come_back_after_changes_and_a_crash() {
        let (f, mut j) = journal("undo");
        let d = Fake::new();
        apply_pointer(&mut j, &d, 7, FAST).unwrap();
        assert_eq!(d.now(), [200, 1, 60]);
        apply_pointer(&mut j, &d, 7, &[(Property::Resolution, Some(100)), FAST[1], FAST[2]]).unwrap();
        assert_eq!(d.now(), [100, 1, 60]);
        // The next start only has the file.
        let mut j = Journal::open(&f).0;
        apply_pointer(&mut j, &d, 7, FAST).unwrap();
        let o = restore_pointers(&mut j, &d);
        assert_eq!(d.now(), [400, 0, 45]);
        assert_eq!((o.restored.len(), o.remaining.len()), (3, 0));
        assert!(j.content().is_empty());
    }

    #[test]
    fn a_setting_that_is_no_longer_wanted_goes_back() {
        let (_, mut j) = journal("unwanted");
        let d = Fake::new();
        apply_pointer(&mut j, &d, 7, FAST).unwrap();
        apply_pointer(&mut j, &d, 7, &[(Property::Linear, Some(1))]).unwrap();
        assert_eq!(d.now(), [400, 1, 45]);
        apply_pointer(&mut j, &d, 7, &[]).unwrap();
        assert_eq!(d.now(), [400, 0, 45]);
        assert!(j.content().is_empty());
    }

    #[test]
    fn a_new_speed_alone_does_not_disturb_the_acceleration() {
        let (_, mut j) = journal("alone");
        let d = Fake::new();
        apply_pointer(&mut j, &d, 7, &[(Property::Resolution, Some(200))]).unwrap();
        assert_eq!(d.now(), [200, 0, 45]);
        restore_pointers(&mut j, &d);
        assert_eq!(d.now(), [400, 0, 45]);
    }

    #[test]
    fn without_a_record_nothing_changes() {
        let mut j = Journal::open(std::path::Path::new("/dev/null/originals.json")).0;
        let d = Fake::new();
        assert!(apply_pointer(&mut j, &d, 7, FAST).is_err());
        assert_eq!(d.now(), [400, 0, 45]);
    }

    #[test]
    fn every_pointer_setting_has_a_name_for_people() {
        for p in Property::ALL {
            assert_ne!(setting_name(p.name()), p.name());
        }
    }

    #[test]
    fn a_disconnected_device_needs_nothing() {
        let (_, mut j) = journal("gone");
        let mut d = Fake::new();
        apply_pointer(&mut j, &d, 7, FAST).unwrap();
        d.connected = false;
        let o = restore_pointers(&mut j, &d);
        assert!(o.remaining.is_empty() && j.content().is_empty());
    }
}
