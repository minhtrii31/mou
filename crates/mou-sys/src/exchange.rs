//! Atomic replacement of two existing bundles. Never fall back to two separate renames.

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub fn swap(a: &Path, b: &Path) -> io::Result<()> {
    // RENAME_NOFOLLOW_ANY rejects traversal but a link itself could still be exchanged.
    if !a.symlink_metadata()?.is_dir() || !b.symlink_metadata()?.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let a = CString::new(a.as_os_str().as_bytes())?;
    let b = CString::new(b.as_os_str().as_bytes())?;
    // From sys/stdio.h. Reject a link anywhere in either path.
    const RENAME_NOFOLLOW_ANY: libc::c_uint = 0x10;
    // SAFETY: both paths are NUL-terminated, live for the call and are only read.
    let result = unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP | RENAME_NOFOLLOW_ANY) };
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn both_copies_survive_exchange_and_rollback_and_links_are_refused() {
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!("swap-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let (a, b) = (root.join("mou.app"), root.join("staged"));
        fs::create_dir(&a).unwrap();
        fs::write(a.join("old"), b"").unwrap();
        assert!(swap(&a, &b).is_err());
        fs::create_dir(&b).unwrap();
        fs::write(b.join("new"), b"").unwrap();
        symlink(&b, root.join("link")).unwrap();
        assert!(swap(&a, &root.join("link")).is_err());
        assert!(a.join("old").exists());
        swap(&a, &b).unwrap();
        assert!(a.join("new").exists() && b.join("old").exists());
        swap(&a, &b).unwrap();
        assert!(a.join("old").exists() && b.join("new").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
