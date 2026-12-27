//! The real Mac: running apps, restoring, the login item, permissions, and Launch Services.

use crate::BUNDLE_ID;
use crate::plan::Places;
use crate::run::System;
use mou_core::text::t;
use mou_core::tf;
use mou_store::journal::Journal;
use mou_store::undo::{self, Outcome};
use mou_sys::app;
use mou_sys::hid::Devices;
use mou_sys::permission::SETTINGS_URL;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// The option that makes mou remove its own login item and end.
pub const UNREGISTER: &str = "--unregister-login-item";

const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";

/// Runs a program of macOS and returns what it printed.
fn output(program: &str, args: &[&str]) -> Result<String, String> {
    let o = Command::new(program).args(args).output().map_err(|e| e.to_string())?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    if o.status.success() { Ok(text(&o.stdout)) } else { Err(text(&o.stderr)) }
}

/// The user's own folder in `/var/folders`.
fn temporary_folder(name: &str) -> Option<PathBuf> {
    let p = PathBuf::from(output("/usr/bin/getconf", &[name]).ok()?);
    p.starts_with("/var/folders").then_some(p)
}

impl Places {
    /// The places on this Mac. `None` without a home folder.
    pub fn of_this_mac() -> Option<Self> {
        // Set by env.sh, so the app knows where it was built.
        let project = option_env!("MOU_ROOT").map(PathBuf::from);
        let mut known_apps = app::locations(BUNDLE_ID);
        // macOS may have forgotten this one after an earlier run.
        known_apps.extend(project.iter().map(|p| p.join("dist/mou.app")));
        Some(Self {
            home: mou_store::home()?,
            applications: "/Applications".into(),
            temporary: ["DARWIN_USER_CACHE_DIR", "DARWIN_USER_TEMP_DIR"]
                .into_iter()
                .filter_map(temporary_folder)
                .collect(),
            project,
            known_apps,
        })
    }
}

pub struct Mac;

/// Whether the process still exists and still is mou, and not a new one with the same number.
fn runs(pid: i32, program: Option<&String>) -> bool {
    program.is_some() && app::executable(pid).as_ref() == program
}

impl System for Mac {
    fn quit_mou(&mut self, _: &[PathBuf]) -> bool {
        let all: Vec<(i32, Option<String>)> =
            app::pids(BUNDLE_ID).into_iter().map(|p| (p, app::executable(p))).collect();
        // Quitting normally releases held buttons and restores settings. If mou hangs, the journal on disk
        // still has the original values.
        for (force, seconds) in [(false, 10), (true, 3)] {
            for (p, _) in all.iter().filter(|(p, e)| runs(*p, e.as_ref())) {
                app::quit(*p, force);
            }
            let end = Instant::now() + Duration::from_secs(seconds);
            while Instant::now() < end {
                if !all.iter().any(|(p, e)| runs(*p, e.as_ref())) {
                    // The preferences service would otherwise write back what it remembers.
                    let _ = output("/usr/bin/defaults", &["delete", BUNDLE_ID]);
                    return true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        false
    }

    fn restore_pointers(&mut self, journal: &mut Journal) -> Outcome {
        undo::restore_pointers(journal, &Devices::scan())
    }

    fn restore_hardware(&mut self, journal: &mut Journal) -> Outcome {
        undo::restore_hardware(journal)
    }

    fn unregister_login_item(&mut self, app: Option<&Path>) -> Result<String, String> {
        match app {
            Some(a) => output(&a.join("Contents/MacOS/mou").to_string_lossy(), &[UNREGISTER]),
            None => Ok(t("login item: no copy of mou is left that could start").into()),
        }
    }

    fn reset_permissions(&mut self, app: Option<&Path>) -> Result<String, String> {
        let reset = || output("/usr/bin/tccutil", &["reset", "All", BUNDLE_ID]);
        let mut r = reset();
        // tccutil only knows apps that macOS has registered, and a copy in the Trash does not count. So a copy
        // is registered for a moment. The folder is on the list of the plan, in case this gets interrupted.
        if let (Err(_), Some(a), Some(folder)) = (&r, app, temporary_folder("DARWIN_USER_TEMP_DIR")) {
            let folder = folder.join(BUNDLE_ID);
            let copy = folder.join("mou.app");
            let text = copy.to_string_lossy();
            r = output("/usr/bin/ditto", &[&a.to_string_lossy(), &text])
                .and_then(|_| output(LSREGISTER, &["-f", &text]))
                .and_then(|_| reset());
            let _ = output(LSREGISTER, &["-u", &text]);
            if let Some(root) = folder.parent() {
                crate::remove::delete(root, &folder).map_err(|e| e.to_string())?;
            }
        }
        match r {
            Ok(_) => Ok(tf!("permission entries of {} were reset", BUNDLE_ID)),
            // Without any copy of the app, macOS cannot find entries, and there may be none.
            Err(e) if app.is_none() && e.contains("-10814") => Ok(
                t("permission entries: macOS does not know mou any more. If System Settings still lists it, remove it there with the minus button").into(),
            ),
            Err(e) => Err(e),
        }
    }

    fn open_permission_settings(&mut self) {
        let _ = output("/usr/bin/open", &[SETTINGS_URL]);
    }

    fn forget_app(&mut self, app: &Path) -> Result<(), String> {
        match output(LSREGISTER, &["-u", &app.to_string_lossy()]) {
            // It was not registered.
            Err(e) if e.contains("-10814") => Ok(()),
            r => r.map(drop),
        }
    }

    fn wait_for_macos(&mut self) {
        std::thread::sleep(Duration::from_secs(1));
    }
}
