//! Deleting, with every check in one place.

use mou_core::text::t;
use mou_core::tf;
use std::io;
use std::path::{Component, Path, PathBuf};

fn refuse(why: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, why.into())
}

/// Deletes one path that belongs to mou.
///
/// `root` is the folder the path must be in. No folder between them may be a symbolic link, because the
/// path would then lead somewhere else. If the path itself is a link, only the link is deleted.
pub fn delete(root: &Path, path: &Path) -> io::Result<()> {
    let inside = path.strip_prefix(root).map_err(|_| refuse(t("it is outside of the expected folder")))?;
    let parts: Vec<Component<'_>> = inside.components().collect();
    if parts.is_empty() || !parts.iter().all(|c| matches!(c, Component::Normal(_))) {
        return Err(refuse(t("this is not a path to a file or folder of mou")));
    }
    if root.parent().is_none() {
        return Err(refuse(t("the whole disk is not a folder to delete from")));
    }
    let mut at = PathBuf::from(root);
    for c in &parts[..parts.len() - 1] {
        at.push(c);
        match at.symlink_metadata() {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err(refuse(tf!("{} is a link or not a folder", at.display()))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        }
    }
    let result = match path.symlink_metadata() {
        // Does not follow links inside of the folder.
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) => Err(e),
    };
    match result {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}
