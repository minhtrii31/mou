//! Things mou remembers that are not settings.

use crate::journal::Identity;
use mou_core::wheel::WheelKind;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnownWheel {
    pub device: Identity,
    pub kind: WheelKind,
}

/// How the user left the main window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Window {
    pub page: String,
    /// Left, bottom, width, height.
    pub frame: Option<[f64; 4]>,
    pub sidebar_hidden: bool,
    pub sidebar_width: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Content {
    /// The profile the user chose by hand. `None` means automatic.
    pub profile: Option<String>,
    pub wheels: Vec<KnownWheel>,
    /// True from the start until a clean end.
    pub running: bool,
    /// Other mouse apps the user has seen the notice about.
    pub accepted_apps: Vec<String>,
    /// How often in a row mou ended right after it started.
    pub crashes: u32,
    /// Unix seconds. A failed check can be retried sooner than the usual interval.
    pub last_update_check: u64,
    pub retry_update_at: u64,
    pub skipped_update: Option<String>,
    /// Whether the user has seen the first settings.
    pub welcomed: bool,
    pub window: Window,
}

/// After this many quick crashes, mou starts paused.
pub const MAX_CRASHES: u32 = 3;

#[derive(Debug)]
pub struct State {
    file: PathBuf,
    content: Content,
}

impl State {
    /// A missing or damaged file only loses conveniences, so it is not an error.
    pub fn open(file: &Path) -> Self {
        let content = std::fs::read(file).ok().and_then(|d| serde_json::from_slice(&d).ok());
        Self { file: file.to_path_buf(), content: content.unwrap_or_default() }
    }

    pub fn content(&self) -> &Content {
        &self.content
    }

    pub fn change(&mut self, f: impl FnOnce(&mut Content)) -> std::io::Result<()> {
        let mut new = self.content.clone();
        f(&mut new);
        if new == self.content {
            return Ok(());
        }
        self.content = new;
        crate::write_atomically(&self.file, &serde_json::to_vec_pretty(&self.content)?)
    }

    /// Notes a start. Returns true if mou crashed too often and should start paused.
    pub fn started(&mut self) -> bool {
        let crashed = self.content.running;
        let _ = self.change(|c| {
            c.crashes = if crashed { c.crashes + 1 } else { 0 };
            c.running = true;
        });
        self.content.crashes >= MAX_CRASHES
    }

    /// Call after mou has worked for a while.
    pub fn stable(&mut self) {
        let _ = self.change(|c| c.crashes = 0);
    }

    pub fn ended(&mut self) {
        let _ = self.change(|c| {
            c.running = false;
            c.crashes = 0;
        });
    }

    pub fn wheel(&self, d: &Identity) -> Option<WheelKind> {
        self.content.wheels.iter().find(|w| w.device.is_same_device(d)).map(|w| w.kind)
    }

    pub fn set_wheel(&mut self, d: &Identity, kind: WheelKind) -> std::io::Result<()> {
        self.change(|c| {
            c.wheels.retain(|w| !w.device.is_same_device(d));
            c.wheels.push(KnownWheel { device: d.clone(), kind });
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_quick_crashes_start_paused() {
        let f = crate::test_folder("crashes").join("state.json");
        assert!(!State::open(&f).started());
        assert!(!State::open(&f).started());
        assert!(!State::open(&f).started());
        assert!(State::open(&f).started());
        State::open(&f).ended();
        assert!(!State::open(&f).started());
        // A crash after a long time does not count with earlier ones.
        State::open(&f).started();
        State::open(&f).stable();
        assert!(!State::open(&f).started());
    }

    #[test]
    fn the_window_is_remembered_and_older_files_still_work() {
        let f = crate::test_folder("window").join("state.json");
        std::fs::write(&f, r#"{"profile": "Work", "crashes": 1}"#).unwrap();
        let mut s = State::open(&f);
        assert_eq!((s.content().profile.as_deref(), &s.content().window), (Some("Work"), &Window::default()));
        let w = Window {
            page: "rules".into(),
            frame: Some([10.0, 20.0, 900.5, 700.0]),
            sidebar_hidden: true,
            sidebar_width: Some(230.0),
        };
        s.change(|c| c.window = w.clone()).unwrap();
        assert_eq!(State::open(&f).content().window, w);
        assert_eq!(State::open(&f).content().crashes, 1);
    }

    #[test]
    fn the_first_settings_are_shown_once() {
        let f = crate::test_folder("welcomed").join("state.json");
        std::fs::write(&f, r#"{"crashes": 0}"#).unwrap();
        let mut s = State::open(&f);
        assert!(!s.content().welcomed);
        s.change(|c| c.welcomed = true).unwrap();
        assert!(State::open(&f).content().welcomed);
    }

    #[test]
    fn a_broken_file_is_ignored() {
        let f = crate::test_folder("broken").join("state.json");
        std::fs::write(&f, "???").unwrap();
        assert_eq!(State::open(&f).content(), &Content::default());
    }
}
