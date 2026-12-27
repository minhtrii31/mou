//! A small log file. It never contains keys, command text, or window titles; callers pass only categories.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const MAX_SIZE: u64 = 512 * 1024;

struct Log {
    path: PathBuf,
    file: Option<File>,
    size: u64,
}

static LOG: OnceLock<Mutex<Log>> = OnceLock::new();

impl Log {
    fn open(path: &Path) -> Self {
        use std::os::unix::fs::OpenOptionsExt;
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let file = std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(path).ok();
        let size = file.as_ref().and_then(|f| f.metadata().ok()).map_or(0, |m| m.len());
        Self { path: path.to_path_buf(), file, size }
    }

    fn write(&mut self, line: &str) {
        if self.size + line.len() as u64 > MAX_SIZE {
            // One older file is enough.
            let _ = std::fs::rename(&self.path, self.path.with_extension("old.log"));
            *self = Self::open(&self.path.clone());
        }
        if let Some(f) = &mut self.file
            && f.write_all(line.as_bytes()).is_ok()
        {
            self.size += line.len() as u64;
        }
    }
}

pub fn start(path: &Path) {
    let _ = LOG.set(Mutex::new(Log::open(path)));
}

/// Writes one line. Not for the event thread, because it touches the disk.
pub fn line(text: &str) {
    if let Some(Ok(mut l)) = LOG.get().map(Mutex::lock) {
        l.write(&format!("{} {}\n", mou_sys::time::local_text(), text.replace('\n', " ")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_stays_small() {
        let p = crate::test_folder("log").join("mou.log");
        let mut l = Log::open(&p);
        let line = "x".repeat(1000) + "\n";
        for _ in 0..1200 {
            l.write(&line);
        }
        assert!(std::fs::metadata(&p).unwrap().len() <= MAX_SIZE);
        assert!(std::fs::metadata(p.with_extension("old.log")).unwrap().len() <= MAX_SIZE);
    }
}
