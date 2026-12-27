//! A copy of the uninstaller outside of the app.
//!
//! The uninstaller lives in the app that it deletes. AppKit loads parts of a window only when it opens, and ends the program if
//! the app around it is gone by then. So for the window at the end, mou starts a copy in the user's own folder for temporary
//! files, and the copy deletes itself.

use crate::{BUNDLE_ID, HELPER, remove};
use std::io;
use std::path::{Path, PathBuf};

const ICON: &str = "mou.icns";

fn folder_in(temporary: &Path) -> PathBuf {
    temporary.join(format!("{BUNDLE_ID}.uninstall"))
}

pub fn folder() -> PathBuf {
    folder_in(&std::env::temp_dir())
}

/// The picture of the app, for the window.
pub fn icon() -> PathBuf {
    folder().join(ICON)
}

/// Copies the uninstaller out of the app and returns where the copy is.
pub fn copy(app: &Path) -> io::Result<PathBuf> {
    copy_to(&std::env::temp_dir(), app)
}

fn copy_to(temporary: &Path, app: &Path) -> io::Result<PathBuf> {
    let folder = folder_in(temporary);
    remove::delete(temporary, &folder)?;
    // Fails if something is there again, so that nobody can slip another program in.
    std::fs::create_dir(&folder)?;
    let program = folder.join(HELPER);
    std::fs::copy(app.join("Contents/Helpers").join(HELPER), &program)?;
    // Only a picture; without it, the window has a plain one.
    let _ = std::fs::copy(app.join("Contents/Resources").join(ICON), folder.join(ICON));
    Ok(program)
}

/// Deletes the copy. macOS allows that while it runs.
pub fn remove() -> io::Result<()> {
    remove::delete(&std::env::temp_dir(), &folder())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_does_not_need_the_app_and_leaves_nothing() {
        let base = std::env::temp_dir().join(format!("mou-outside-{}", std::process::id()));
        let app = base.join("mou.app");
        std::fs::create_dir_all(app.join("Contents/Helpers")).unwrap();
        std::fs::create_dir_all(app.join("Contents/Resources")).unwrap();
        std::fs::write(app.join("Contents/Helpers").join(HELPER), "program").unwrap();
        std::fs::write(app.join("Contents/Resources").join(ICON), "picture").unwrap();
        // Something left over from an interrupted run.
        std::fs::create_dir(folder_in(&base)).unwrap();
        std::fs::write(folder_in(&base).join("old"), "").unwrap();

        let copy = copy_to(&base, &app).unwrap();
        std::fs::remove_dir_all(&app).unwrap();
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), "program");
        assert!(copy.with_file_name(ICON).is_file() && !copy.with_file_name("old").exists());
        remove::delete(&base, &folder_in(&base)).unwrap();
        assert!(!folder_in(&base).exists());

        assert!(copy_to(&base, &app).is_err(), "without a helper there is no copy");
        std::fs::remove_dir_all(&base).unwrap();
    }
}
