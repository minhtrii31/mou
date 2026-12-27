//! What belongs to mou. Every path is spelled out here; nothing is found by a loose pattern.

use crate::{BUNDLE_ID, HELPER, PROGRAM};
use mou_core::text::t;
use std::path::{Path, PathBuf};

/// Where to look. Tests use made-up folders.
#[derive(Clone, Debug)]
pub struct Places {
    pub home: PathBuf,
    /// `/Applications`
    pub applications: PathBuf,
    /// The user's folders for temporary files and caches in `/var/folders`.
    pub temporary: Vec<PathBuf>,
    /// The project folder with the source code. It is never touched.
    pub project: Option<PathBuf>,
    /// Further places where the app may be, for example from Launch Services.
    pub known_apps: Vec<PathBuf>,
}

impl Places {
    /// The only data folder that gets deleted. A folder from `MOU_HOME` never is.
    pub fn data(&self) -> PathBuf {
        self.home.join("Library/Application Support/mou")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    pub what: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Files and folders in the user's Library.
    pub data: Vec<Item>,
    pub apps: Vec<PathBuf>,
    /// Copies of the app in the project folder. They stay, but macOS is told to forget them.
    pub project_apps: Vec<PathBuf>,
    /// Something called mou.app that macOS does not let us look into, so it cannot be deleted safely.
    pub locked_apps: Vec<PathBuf>,
    /// Folders that macOS did not let us read.
    pub unreadable: Vec<PathBuf>,
}

fn exists(p: &Path) -> bool {
    p.symlink_metadata().is_ok()
}

/// `2F3A…-…` as macOS puts it into file names.
fn is_uuid(s: &str) -> bool {
    s.len() == 36
        && s.char_indices()
            .all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() })
}

/// Files in `folder` whose names pass a strict test.
fn matching(folder: &Path, unreadable: &mut Vec<PathBuf>, test: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let list = match std::fs::read_dir(folder) {
        Ok(l) => l,
        Err(e) => {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                unreadable.push(folder.to_path_buf());
            }
            return Vec::new();
        }
    };
    let mut out: Vec<PathBuf> =
        list.flatten().filter(|e| e.file_name().to_str().is_some_and(&test)).map(|e| e.path()).collect();
    out.sort();
    out
}

/// `mou-2026-12-27-183005.ips`, possibly with a number after the time.
fn looks_like_crash_report(name: &str) -> bool {
    [PROGRAM, HELPER].iter().any(|p| {
        name.strip_prefix(p).and_then(|r| r.strip_prefix('-')).is_some_and(|r| {
            r.starts_with(|c: char| c.is_ascii_digit()) && (r.ends_with(".ips") || r.ends_with(".crash"))
        })
    })
}

/// Other programs may be called "mou" as well, so the report itself has to name this one.
fn is_our_crash_report(p: &Path) -> bool {
    use std::io::Read;
    if !p.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return false;
    }
    let mut head = Vec::new();
    let Ok(f) = std::fs::File::open(p) else { return false };
    if f.take(64 * 1024).read_to_end(&mut head).is_err() {
        return false;
    }
    let text: String = String::from_utf8_lossy(&head).split_whitespace().collect();
    text.contains(&format!("\"bundleID\":\"{BUNDLE_ID}\""))
        || text.contains(&format!("\"app_name\":\"{HELPER}\""))
}

fn is_locked(p: &Path) -> bool {
    use std::io::ErrorKind::PermissionDenied;
    exists(p) && std::fs::read(p.join("Contents/Info.plist")).is_err_and(|e| e.kind() == PermissionDenied)
}

/// Whether a folder is a copy of mou, according to its own Info.plist.
pub fn is_our_app(p: &Path) -> bool {
    let real = p.symlink_metadata().is_ok_and(|m| m.is_dir());
    let plist = std::fs::read_to_string(p.join("Contents/Info.plist")).unwrap_or_default();
    let compact: String = plist.split_whitespace().collect();
    real && compact.contains(&format!("<key>CFBundleIdentifier</key><string>{BUNDLE_ID}</string>"))
}

impl Plan {
    pub fn new(places: &Places) -> Self {
        let mut plan = Self::default();
        let lib = places.home.join("Library");
        let mut add = |path: PathBuf, what| plan.data.push(Item { path, what });
        // Includes the update folder and the previous bundle if a restart was interrupted.
        add(places.data(), t("settings, history, updates, and log"));
        add(lib.join(format!("Preferences/{BUNDLE_ID}.plist")), t("preferences"));
        add(lib.join(format!("Caches/{BUNDLE_ID}")), t("cache"));
        add(lib.join(format!("HTTPStorages/{BUNDLE_ID}")), t("HTTP storage"));
        add(lib.join(format!("HTTPStorages/{BUNDLE_ID}.binarycookies")), t("HTTP storage"));
        add(lib.join(format!("WebKit/{BUNDLE_ID}")), t("WebKit storage"));
        add(lib.join(format!("Saved Application State/{BUNDLE_ID}.savedState")), t("saved window state"));
        add(lib.join(format!("Containers/{BUNDLE_ID}")), t("container"));
        add(lib.join(format!("Application Scripts/{BUNDLE_ID}")), t("script folder"));
        for folder in &places.temporary {
            add(folder.join(BUNDLE_ID), t("temporary files"));
        }

        let unreadable = &mut plan.unreadable;
        let by_host = format!("{BUNDLE_ID}.");
        for p in matching(&lib.join("Preferences/ByHost"), unreadable, |n| {
            n.strip_prefix(&by_host).and_then(|r| r.strip_suffix(".plist")).is_some_and(is_uuid)
        }) {
            plan.data.push(Item { path: p, what: t("preferences for this Mac") });
        }
        for folder in ["Logs/DiagnosticReports", "Logs/DiagnosticReports/Retired"] {
            for p in matching(&lib.join(folder), unreadable, looks_like_crash_report) {
                if is_our_crash_report(&p) {
                    plan.data.push(Item { path: p, what: t("crash report") });
                }
            }
        }
        plan.data.retain(|i| exists(&i.path));

        let trash = places.home.join(".Trash");
        let mut apps = vec![
            places.applications.join("mou.app"),
            places.home.join("Applications/mou.app"),
            trash.join("mou.app"),
        ];
        // Finder adds the time to a name that is already in the Trash.
        apps.extend(matching(&trash, unreadable, |n| {
            n.strip_prefix("mou ")
                .and_then(|r| r.strip_suffix(".app"))
                .is_some_and(|r| r.chars().all(|c| c.is_ascii_digit() || " .-".contains(c)))
        }));
        apps.extend(places.known_apps.iter().cloned());
        plan.locked_apps = apps.iter().filter(|a| is_locked(a)).cloned().collect();
        plan.locked_apps.sort();
        plan.locked_apps.dedup();
        for a in apps.into_iter().filter(|a| is_our_app(a)) {
            let list = match &places.project {
                Some(p) if a.starts_with(p) => &mut plan.project_apps,
                _ => &mut plan.apps,
            };
            if !list.contains(&a) {
                list.push(a);
            }
        }
        plan
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty() && self.apps.is_empty()
    }
}
