//! What mou keeps on disk, all in one folder: settings with their history, the original values of
//! everything mou changed, a little state, and the log.
#![forbid(unsafe_code)]

pub mod config;
pub mod journal;
pub mod log;
pub mod state;
pub mod undo;

use std::path::{Path, PathBuf};

/// Where mou keeps its data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    pub data: PathBuf,
}

impl Paths {
    /// `MOU_HOME` during development, otherwise the folder in Application Support.
    pub fn from_env() -> Option<Self> {
        let data = match std::env::var_os("MOU_HOME").filter(|v| !v.is_empty()) {
            Some(d) => PathBuf::from(d),
            None => home()?.join("Library/Application Support/mou"),
        };
        data.is_absolute().then_some(Self { data })
    }

    pub fn config(&self) -> PathBuf {
        self.data.join("config.toml")
    }

    pub fn history(&self) -> PathBuf {
        self.data.join("history")
    }

    /// Original pointer settings of macOS.
    pub fn journal(&self) -> PathBuf {
        self.data.join("originals.json")
    }

    /// Original settings inside of devices. Another thread writes these, so they have a file of their own.
    pub fn hardware_journal(&self) -> PathBuf {
        self.data.join("originals-hardware.json")
    }

    pub fn state(&self) -> PathBuf {
        self.data.join("state.json")
    }

    pub fn log(&self) -> PathBuf {
        self.data.join("mou.log")
    }
}

pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute() && h.parent().is_some())
}

/// Replaces a file completely or not at all.
pub fn write_atomically(file: &Path, content: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    // A config that is a link, for example into a folder with dotfiles, stays a link.
    let target = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let folder = target.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(folder)?;
    let mut name = target.file_name().ok_or(std::io::ErrorKind::InvalidInput)?.to_os_string();
    name.push(".new");
    let temporary = folder.join(name);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        // Commands in the config are nobody else's business.
        .mode(0o600)
        .open(&temporary)?;
    f.write_all(content)?;
    f.sync_all()?;
    std::fs::rename(&temporary, &target)
}

#[cfg(test)]
pub(crate) fn test_folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mou-store-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
