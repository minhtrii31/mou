//! The config file and its earlier versions.

use crate::{Paths, write_atomically};
use mou_core::config::{Config, ConfigError, parse, render, update_text};
use mou_core::text::t;
use mou_core::tf;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

/// An earlier version of the config file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    /// Local time, for example `2026-12-27 18.30.05.123`. Also the file name.
    pub name: String,
}

#[derive(Debug)]
pub struct Store {
    paths: Paths,
    /// What the file contained when mou last read or wrote it.
    text: String,
    config: Arc<Config>,
    error: Option<ConfigError>,
    /// The names of the history, because the interface asks for them all the time.
    history: RefCell<Option<Vec<Version>>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Loaded {
    Unchanged,
    New,
    /// The file is broken, and the last valid settings stay in use.
    Invalid,
}

impl Store {
    /// Reads the config, or writes a first one.
    pub fn open(paths: Paths) -> Result<Self, String> {
        std::fs::create_dir_all(&paths.data)
            .map_err(|e| tf!("{} cannot be created: {}", paths.data.display(), e))?;
        let mut s = Self {
            paths,
            text: String::new(),
            config: Arc::new(Config::starter()),
            error: None,
            history: RefCell::default(),
        };
        if !s.paths.config().exists() {
            let text = render(&s.config);
            write_atomically(&s.paths.config(), text.as_bytes())
                .map_err(|e| tf!("{} cannot be written: {}", s.paths.config().display(), e))?;
        }
        if s.reload()? == Loaded::Invalid {
            // Better the last good version than none at all.
            let good = s.versions().into_iter().find_map(|v| parse(&s.version_text(&v)?).ok());
            s.config = Arc::new(good.unwrap_or_else(Config::starter));
        }
        Ok(s)
    }

    pub fn config(&self) -> &Arc<Config> {
        &self.config
    }

    pub fn error(&self) -> Option<&ConfigError> {
        self.error.as_ref()
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// Reads the file again.
    pub fn reload(&mut self) -> Result<Loaded, String> {
        self.history.replace(None);
        let file = self.paths.config();
        let text = match std::fs::read(&file) {
            Ok(t) => String::from_utf8(t).unwrap_or_else(|e| {
                // Decode what is readable, so that the error can point to the line.
                String::from_utf8_lossy(e.as_bytes()).into_owned()
            }),
            Err(e) => return Err(tf!("{} cannot be read: {}", file.display(), e)),
        };
        if text == self.text {
            return Ok(Loaded::Unchanged);
        }
        let parsed = parse(&text);
        self.text = text;
        match parsed {
            Ok(c) => {
                self.error = None;
                self.config = Arc::new(c);
                self.remember();
                Ok(Loaded::New)
            }
            Err(e) => {
                self.error = Some(e);
                Ok(Loaded::Invalid)
            }
        }
    }

    /// Writes changed settings and keeps comments and order of the file.
    pub fn save(&mut self, config: Config) -> Result<(), String> {
        if self.error.is_some() {
            return Err(
                t("The config file has an error. Fix it or go back to an earlier version first.").into()
            );
        }
        if std::fs::read_to_string(self.paths.config()).is_ok_and(|t| t != self.text) {
            return Err(
                t("The config file has just been changed by another program. Please try again.").into()
            );
        }
        let text = update_text(&self.text, &config);
        self.write(text)
    }

    /// Replaces the whole file, for example with an earlier version or an import.
    pub fn replace(&mut self, text: String) -> Result<(), String> {
        if self.error.is_some() {
            // Someone typed this, so it must not get lost.
            let broken = self.paths.data.join("config.broken.toml");
            write_atomically(&broken, self.text.as_bytes()).map_err(|e| e.to_string())?;
        }
        self.write(text)
    }

    fn write(&mut self, text: String) -> Result<(), String> {
        // What cannot be read back must not reach the disk.
        let config = parse(&text).map_err(|e| e.to_string())?;
        write_atomically(&self.paths.config(), text.as_bytes())
            .map_err(|e| tf!("the settings cannot be saved: {}", e))?;
        self.text = text;
        self.config = Arc::new(config);
        self.error = None;
        self.remember();
        Ok(())
    }

    // ---- history ----

    /// Adds the current text to the history, whose newest entry is always the version in use.
    fn remember(&self) {
        let versions = self.versions();
        if versions.first().and_then(|v| self.version_text(v)).as_ref() == Some(&self.text) {
            return;
        }
        let mut name = mou_sys::time::local_text();
        // The clock may have been set back.
        if let Some(newest) = versions.first().filter(|v| v.name >= name) {
            name = format!("{}+", newest.name);
        }
        let _ = write_atomically(&self.file(&name), self.text.as_bytes());
        for old in versions.iter().skip((self.config.general.keep_versions as usize).max(1) - 1) {
            let _ = std::fs::remove_file(self.file(&old.name));
        }
        self.history.replace(None);
    }

    fn file(&self, name: &str) -> PathBuf {
        self.paths.history().join(format!("{}.toml", name.replace(':', ".")))
    }

    /// Newest first. The first one is in use.
    pub fn versions(&self) -> Vec<Version> {
        self.history.borrow_mut().get_or_insert_with(|| self.read_versions()).clone()
    }

    fn read_versions(&self) -> Vec<Version> {
        let Ok(list) = std::fs::read_dir(self.paths.history()) else { return Vec::new() };
        let mut out: Vec<Version> = list
            .flatten()
            .filter_map(|e| {
                Some(Version { name: e.file_name().to_str()?.strip_suffix(".toml")?.to_string() })
            })
            .collect();
        out.sort_by(|a, b| b.cmp(a));
        out
    }

    pub fn version_text(&self, v: &Version) -> Option<String> {
        std::fs::read_to_string(self.file(&v.name)).ok()
    }

    pub fn restore(&mut self, v: &Version) -> Result<(), String> {
        let text = self.version_text(v).ok_or(t("this version cannot be read"))?;
        self.replace(text)
    }
}

/// How two versions differ, in a few words.
pub fn summary(old: &str, new: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let mut left = a.clone();
    let mut added: Vec<&str> = Vec::new();
    for l in b {
        match left.iter().position(|x| *x == l) {
            Some(i) => drop(left.remove(i)),
            None => added.push(l),
        }
    }
    let shown = |l: &&&str| !l.trim().is_empty() && !l.trim_start().starts_with('#');
    let short = |l: &str| {
        // Commands may contain private things, and the list is visible at a glance.
        if l.contains("\"run ") {
            t("a shell command").to_string()
        } else {
            l.trim().chars().take(60).collect()
        }
    };
    let changes: Vec<String> = added
        .iter()
        .filter(shown)
        .map(|l| short(l))
        .chain(left.iter().filter(shown).filter(|_| added.is_empty()).map(|l| tf!("Removed {}", short(l))))
        .collect();
    match changes.as_slice() {
        [] => t("Order or comments").into(),
        [one] => one.clone(),
        [one, rest @ ..] => tf!("{} and {} more", one, rest.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> Store {
        Store::open(Paths { data: crate::test_folder(name) }).unwrap()
    }

    fn reversed(s: &Store, on: bool) -> Config {
        let mut c = (**s.config()).clone();
        c.rules[0].scroll.vertical.get_or_insert_default().reverse = Some(on);
        c
    }

    #[test]
    fn a_first_start_writes_a_valid_file() {
        let s = store("start");
        assert!(s.error().is_none());
        assert!(s.paths().config().exists());
        assert_eq!(s.versions().len(), 1);
    }

    #[test]
    fn a_broken_file_keeps_the_last_settings_and_names_the_line() {
        let mut s = store("invalid");
        s.save(reversed(&s, true)).unwrap();
        let good = s.config().clone();
        let text = std::fs::read_to_string(s.paths().config()).unwrap();
        let line = text.lines().count() + 1;
        std::fs::write(s.paths().config(), format!("{text}speed = = 3\n")).unwrap();
        assert_eq!(s.reload().unwrap(), Loaded::Invalid);
        assert_eq!(s.error().unwrap().line, line);
        assert_eq!(*s.config(), good);
        assert!(s.save(reversed(&s, false)).is_err(), "the interface must not overwrite a file being edited");
        // A start with the broken file uses the newest good version.
        assert_eq!(*Store::open(s.paths().clone()).unwrap().config(), good);
        // Going back keeps the broken text.
        let v = s.versions()[0].clone();
        s.restore(&v).unwrap();
        assert!(s.error().is_none());
        assert!(
            std::fs::read_to_string(s.paths().data.join("config.broken.toml")).unwrap().contains("= = 3")
        );
    }

    #[test]
    fn every_change_can_be_undone() {
        let mut s = store("history");
        let start = s.config().clone();
        s.save(reversed(&s, true)).unwrap();
        s.save(reversed(&s, false)).unwrap();
        let v = s.versions();
        assert_eq!(v.len(), 3);
        s.restore(&v[2]).unwrap();
        assert_eq!(*s.config(), start);
        // Restoring is a change as well, so nothing is lost.
        assert_eq!(s.versions().len(), 4);
        // Edits from a text editor are part of the history.
        std::fs::write(s.paths().config(), "version = 1\n").unwrap();
        assert_eq!(s.reload().unwrap(), Loaded::New);
        assert_eq!(s.versions().len(), 5);
        assert_eq!(s.reload().unwrap(), Loaded::Unchanged);
    }

    #[test]
    fn changes_from_outside_are_not_overwritten() {
        let mut s = store("outside");
        std::fs::write(s.paths().config(), "version = 1 # mine\n").unwrap();
        assert!(s.save(reversed(&s, true)).is_err());
        assert_eq!(std::fs::read_to_string(s.paths().config()).unwrap(), "version = 1 # mine\n");
    }

    #[test]
    fn old_versions_are_dropped() {
        let mut s = store("drop");
        let mut c = (**s.config()).clone();
        c.general.keep_versions = 3;
        s.save(c).unwrap();
        for i in 0..6 {
            s.save(reversed(&s, i % 2 == 0)).unwrap();
        }
        assert_eq!(s.versions().len(), 3);
        let newest = s.version_text(&s.versions()[0]).unwrap();
        assert_eq!(newest, std::fs::read_to_string(s.paths().config()).unwrap());
    }

    #[test]
    fn a_linked_config_stays_a_link() {
        let mut s = store("link");
        let real = crate::test_folder("link-target").join("mou.toml");
        std::fs::rename(s.paths().config(), &real).unwrap();
        std::os::unix::fs::symlink(&real, s.paths().config()).unwrap();
        s.save(reversed(&s, true)).unwrap();
        assert!(s.paths().config().symlink_metadata().unwrap().is_symlink());
        assert!(std::fs::read_to_string(&real).unwrap().contains("reverse = true"));
    }

    #[test]
    fn summaries_are_short_and_hide_commands() {
        assert_eq!(summary("a = 1\n", "a = 2\n"), "a = 2");
        assert_eq!(summary("a = 1\nb = 1\n", "a = 1\n"), "Removed b = 1");
        assert_eq!(summary("", "click = \"run secret\"\nb = 1"), "a shell command and 1 more");
        assert_eq!(summary("a = 1\n# x\n", "a = 1\n# y\n"), "Order or comments");
    }
}
