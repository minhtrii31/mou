//! Waits for changes of the config file without polling.

use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Watches a file and its folder. Editors often replace a file instead of changing it, which only the folder
/// notices.
pub struct FileWatch {
    queue: OwnedFd,
    file: PathBuf,
    folder: PathBuf,
    open: Vec<OwnedFd>,
}

fn open_for_events(p: &Path) -> Option<OwnedFd> {
    let c = CString::new(p.as_os_str().as_bytes()).ok()?;
    // SAFETY: `c` is a valid string; the result is checked before it is owned.
    unsafe {
        let fd = libc::open(c.as_ptr(), libc::O_EVTONLY | libc::O_CLOEXEC);
        (fd >= 0).then(|| OwnedFd::from_raw_fd(fd))
    }
}

impl FileWatch {
    pub fn new(file: &Path) -> std::io::Result<Self> {
        // SAFETY: takes nothing; the result is checked before it is owned.
        let queue = unsafe {
            let q = libc::kqueue();
            if q < 0 {
                return Err(std::io::Error::last_os_error());
            }
            OwnedFd::from_raw_fd(q)
        };
        let folder = file.parent().unwrap_or(Path::new("/")).to_path_buf();
        let mut w = Self { queue, file: file.to_path_buf(), folder, open: vec![] };
        w.arm()?;
        Ok(w)
    }

    fn arm(&mut self) -> std::io::Result<()> {
        self.open = [&self.folder, &self.file].into_iter().filter_map(|p| open_for_events(p)).collect();
        for fd in &self.open {
            self.add(fd.as_raw_fd())?;
        }
        Ok(())
    }

    fn add(&self, fd: RawFd) -> std::io::Result<()> {
        let change = libc::kevent {
            ident: fd as usize,
            filter: libc::EVFILT_VNODE,
            flags: libc::EV_ADD | libc::EV_CLEAR,
            fflags: libc::NOTE_WRITE
                | libc::NOTE_EXTEND
                | libc::NOTE_ATTRIB
                | libc::NOTE_DELETE
                | libc::NOTE_RENAME,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        // SAFETY: one valid change, no output.
        let r = unsafe {
            libc::kevent(
                self.queue.as_raw_fd(),
                &raw const change,
                1,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
            )
        };
        if r < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
    }

    fn wait_once(&self, timeout: Option<Duration>) -> bool {
        // SAFETY: a zeroed kevent is a valid value for an output buffer.
        let mut event: libc::kevent = unsafe { std::mem::zeroed() };
        let time = timeout.map(|t| libc::timespec {
            tv_sec: t.as_secs() as libc::time_t,
            tv_nsec: t.subsec_nanos().into(),
        });
        let time = time.as_ref().map_or(std::ptr::null(), std::ptr::from_ref);
        // SAFETY: the output has room for one event, and `time` is null or valid.
        unsafe { libc::kevent(self.queue.as_raw_fd(), std::ptr::null(), 0, &raw mut event, 1, time) > 0 }
    }

    /// Sleeps until something in the folder changed and has been quiet for a moment.
    pub fn wait(&mut self, timeout: Option<Duration>) -> bool {
        if !self.wait_once(timeout) {
            return false;
        }
        // An editor writes in several steps. Read the file only after the last one.
        while self.wait_once(Some(Duration::from_millis(60))) {}
        // The file may be a new one with the same name.
        let _ = self.arm();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_writes_and_replacements() {
        let dir = std::env::temp_dir().join(format!("watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        std::fs::write(&file, "a").unwrap();
        let mut w = FileWatch::new(&file).unwrap();
        let short = Some(Duration::from_millis(50));
        let long = Some(Duration::from_secs(5));
        while w.wait(short) {}
        std::fs::write(&file, "b").unwrap();
        assert!(w.wait(long));
        std::fs::write(dir.join("new"), "c").unwrap();
        std::fs::rename(dir.join("new"), &file).unwrap();
        assert!(w.wait(long));
        // The replaced file is still being watched.
        std::fs::write(&file, "d").unwrap();
        assert!(w.wait(long));
        assert!(!w.wait(short));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
