//! The record of original values. It is written to disk before mou changes anything, so the originals
//! survive a crash.

use mou_core::tf;
use mou_core::types::DeviceInfo;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What identifies a device across restarts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub vendor: u32,
    pub product: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<u64>,
}

impl From<&DeviceInfo> for Identity {
    fn from(d: &DeviceInfo) -> Self {
        Self {
            vendor: d.vendor,
            product: d.product,
            name: d.name.clone(),
            serial: d.serial.clone(),
            location: d.location,
        }
    }
}

impl Identity {
    /// Whether this is the same device, at any USB port.
    pub fn is_same_device(&self, o: &Self) -> bool {
        (self.vendor, self.product, &self.name, &self.serial) == (o.vendor, o.product, &o.name, &o.serial)
    }
}

/// A pointer property that macOS keeps while the device is connected.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointerEntry {
    pub device: Identity,
    /// The registry ID. It changes when the device is connected again, and then macOS has reset the value.
    pub connection: u64,
    pub property: String,
    pub original: i64,
    pub written: i64,
}

/// A setting stored inside of a device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardwareEntry {
    pub device: Identity,
    /// Position behind a receiver; 0xff for a device that is connected directly.
    pub slot: u8,
    /// `dpi`, `high-resolution-wheel`, or `control-0x00c3`.
    pub setting: String,
    pub original: u32,
    pub written: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    #[serde(default)]
    pub pointer: Vec<PointerEntry>,
    #[serde(default)]
    pub hardware: Vec<HardwareEntry>,
}

impl Content {
    pub fn is_empty(&self) -> bool {
        self.pointer.is_empty() && self.hardware.is_empty()
    }
}

#[derive(Debug)]
pub struct Journal {
    file: PathBuf,
    content: Content,
}

impl Journal {
    /// Opens the journal. A damaged file is kept under another name and reported.
    pub fn open(file: &Path) -> (Self, Option<String>) {
        let mut problem = None;
        let content = match std::fs::read(file) {
            Ok(data) => serde_json::from_slice(&data).unwrap_or_else(|e| {
                let _ = std::fs::rename(file, file.with_extension("damaged.json"));
                problem = Some(tf!("the record of original settings was damaged: {}", e));
                Content::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Content::default(),
            Err(e) => {
                problem = Some(tf!("the record of original settings cannot be read: {}", e));
                Content::default()
            }
        };
        (Self { file: file.to_path_buf(), content }, problem)
    }

    pub fn content(&self) -> &Content {
        &self.content
    }

    fn change(&mut self, f: impl FnOnce(&mut Content)) -> std::io::Result<()> {
        let mut new = self.content.clone();
        f(&mut new);
        if new == self.content {
            return Ok(());
        }
        crate::write_atomically(&self.file, &serde_json::to_vec_pretty(&new)?)?;
        self.content = new;
        Ok(())
    }

    /// Records that `property` is about to change from `current` to `new`. Returns the original value, which
    /// is not `current` if mou itself wrote that one earlier. If this fails, the caller must not change
    /// anything.
    pub fn before_pointer_change(
        &mut self,
        device: &Identity,
        connection: u64,
        property: &str,
        current: i64,
        new: i64,
    ) -> std::io::Result<i64> {
        let old = self
            .content
            .pointer
            .iter()
            .position(|e| e.connection == connection && e.device == *device && e.property == property);
        let original = match old {
            Some(i) if self.content.pointer[i].written == current => self.content.pointer[i].original,
            // mou did not write this value, so the user or another program did, and it is a new original.
            _ => current,
        };
        let entry = PointerEntry {
            device: device.clone(),
            connection,
            property: property.into(),
            original,
            written: new,
        };
        self.change(|c| match old {
            Some(i) => c.pointer[i] = entry,
            None => c.pointer.push(entry),
        })?;
        Ok(original)
    }

    pub fn forget_pointer(&mut self, connection: u64, property: &str) -> std::io::Result<()> {
        self.change(|c| c.pointer.retain(|e| e.connection != connection || e.property != property))
    }

    /// Like [`Journal::before_pointer_change`], for a setting inside of a device. A device keeps it when it
    /// is disconnected, so the first original counts.
    pub fn before_hardware_change(
        &mut self,
        device: &Identity,
        slot: u8,
        setting: &str,
        current: u32,
        new: u32,
    ) -> std::io::Result<()> {
        self.change(|c| {
            let same = |e: &&mut HardwareEntry| {
                e.device.is_same_device(device) && e.slot == slot && e.setting == setting
            };
            match c.hardware.iter_mut().find(same) {
                Some(e) => {
                    // Another program or the device's own button has changed it since.
                    if e.written != current && e.original != current {
                        e.original = current;
                    }
                    e.written = new;
                }
                None => c.hardware.push(HardwareEntry {
                    device: device.clone(),
                    slot,
                    setting: setting.into(),
                    original: current,
                    written: new,
                }),
            }
        })
    }

    pub fn forget_hardware(&mut self, entry: &HardwareEntry) -> std::io::Result<()> {
        self.change(|c| {
            c.hardware.retain(|e| {
                !(e.device.is_same_device(&entry.device)
                    && e.slot == entry.slot
                    && e.setting == entry.setting)
            });
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> Identity {
        Identity { vendor: 1, product: 2, name: "Mouse".into(), serial: None, location: Some(3) }
    }

    fn file(name: &str) -> PathBuf {
        crate::test_folder(name).join("originals.json")
    }

    #[test]
    fn the_first_value_stays_the_original() {
        let f = file("first");
        let (mut j, _) = Journal::open(&f);
        assert_eq!(j.before_pointer_change(&device(), 9, "resolution", 400, 200).unwrap(), 400);
        assert_eq!(j.before_pointer_change(&device(), 9, "resolution", 200, 100).unwrap(), 400);
        // After a crash, the file still knows it.
        let (mut j, problem) = Journal::open(&f);
        assert!(problem.is_none());
        assert_eq!(j.before_pointer_change(&device(), 9, "resolution", 100, 50).unwrap(), 400);
        j.forget_pointer(9, "resolution").unwrap();
        assert!(Journal::open(&f).0.content().is_empty());
    }

    #[test]
    fn a_value_from_someone_else_is_a_new_original() {
        let (mut j, _) = Journal::open(&file("else"));
        j.before_pointer_change(&device(), 9, "resolution", 400, 200).unwrap();
        assert_eq!(j.before_pointer_change(&device(), 9, "resolution", 300, 100).unwrap(), 300);
        // A new connection starts fresh, even if the value looks like one of mou's.
        assert_eq!(j.before_pointer_change(&device(), 10, "resolution", 100, 50).unwrap(), 100);
    }

    #[test]
    fn hardware_originals_survive_reconnecting() {
        let (mut j, _) = Journal::open(&file("hardware"));
        j.before_hardware_change(&device(), 1, "dpi", 800, 1600).unwrap();
        let elsewhere = Identity { location: Some(77), ..device() };
        j.before_hardware_change(&elsewhere, 1, "dpi", 1600, 3200).unwrap();
        assert_eq!(j.content().hardware.len(), 1);
        assert_eq!(j.content().hardware[0].original, 800);
        // The mouse was switched off and has gone back to its own value.
        j.before_hardware_change(&device(), 1, "dpi", 800, 3200).unwrap();
        assert_eq!(j.content().hardware[0].original, 800);
    }

    #[test]
    fn a_damaged_file_is_reported_and_kept() {
        let f = file("damaged");
        std::fs::write(&f, "{oops").unwrap();
        let (j, problem) = Journal::open(&f);
        assert!(problem.is_some() && j.content().is_empty());
        assert!(f.with_extension("damaged.json").exists());
    }

    #[test]
    fn nothing_is_recorded_if_the_disk_refuses() {
        let (mut j, _) = Journal::open(Path::new("/dev/null/originals.json"));
        assert!(j.before_pointer_change(&device(), 9, "resolution", 400, 200).is_err());
        assert!(j.content().is_empty());
    }
}
