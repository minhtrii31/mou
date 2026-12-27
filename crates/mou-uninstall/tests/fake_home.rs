//! Runs the uninstaller against a made-up home folder full of files that look like mou's but are not.

use mou_store::journal::{Identity, Journal};
use mou_store::undo::Outcome;
use mou_uninstall::plan::{Places, Plan};
use mou_uninstall::remove::delete;
use mou_uninstall::run::{System, describe, uninstall};
use std::collections::BTreeSet;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

struct Fake {
    log: Vec<String>,
    quits: bool,
    permissions: Result<String, String>,
    /// A file that macOS writes a little later.
    late: Option<PathBuf>,
}

impl Default for Fake {
    fn default() -> Self {
        Self { log: vec![], quits: true, permissions: Ok(String::new()), late: None }
    }
}

impl System for Fake {
    fn quit_mou(&mut self, _: &[PathBuf]) -> bool {
        self.log.push("quit".into());
        self.quits
    }
    fn restore_pointers(&mut self, j: &mut Journal) -> Outcome {
        self.log.push("restore".into());
        let mut o = Outcome::default();
        for e in j.content().pointer.clone() {
            j.forget_pointer(e.connection, &e.property).unwrap();
            o.restored.push(e.property);
        }
        o
    }
    fn restore_hardware(&mut self, j: &mut Journal) -> Outcome {
        let far = |e: &mou_store::journal::HardwareEntry| {
            format!("{} of {}: not connected", e.setting, e.device.name)
        };
        Outcome { remaining: j.content().hardware.iter().map(far).collect(), ..Default::default() }
    }
    fn unregister_login_item(&mut self, app: Option<&Path>) -> Result<String, String> {
        self.log.push(format!("login {}", app.is_some_and(Path::exists)));
        Ok("login item removed".into())
    }
    fn reset_permissions(&mut self, _: Option<&Path>) -> Result<String, String> {
        self.log.push("permissions".into());
        self.permissions.clone()
    }
    fn open_permission_settings(&mut self) {
        self.log.push("open settings".into());
    }
    fn wait_for_macos(&mut self) {
        if let Some(p) = self.late.take() {
            put(p, "late");
        }
    }
    fn forget_app(&mut self, app: &Path) -> Result<(), String> {
        self.log.push(format!("forget {}", app.file_name().unwrap().display()));
        Ok(())
    }
}

struct Home {
    root: PathBuf,
    places: Places,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn put(p: PathBuf, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn app(p: &Path, id: &str) {
    put(
        p.join("Contents/Info.plist"),
        &format!("<plist><dict>\n<key>CFBundleIdentifier</key>\n\t<string>{id}</string></dict></plist>"),
    );
    put(p.join("Contents/MacOS/mou"), "program");
}

fn all_files(root: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(d) = open.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                open.push(e.path());
            }
            out.insert(e.path().strip_prefix(root).unwrap().to_path_buf());
        }
    }
    out
}

impl Home {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("mou-home-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("Users/me");
        std::fs::create_dir_all(&home).unwrap();
        let places = Places {
            applications: root.join("Applications"),
            temporary: vec![root.join("var/C"), root.join("var/T")],
            project: Some(home.join("Desktop/mou")),
            known_apps: vec![home.join("Desktop/mou/dist/mou.app")],
            home,
        };
        Self { root, places }
    }

    fn library(&self) -> PathBuf {
        self.places.home.join("Library")
    }

    /// Files that are not mou's, with names as close as possible.
    fn add_lookalikes(&self) {
        for f in [
            "Application Support/examplemouse/examplemouse.json",
            "Application Support/mouse/config.toml",
            "Application Support/mou2/config.toml",
            "Application Support/Mou Editor/config.toml",
            "Preferences/com.example.ExampleMouse.plist",
            "Preferences/local.mou.app2.plist",
            "Preferences/local.mou.plist",
            "Preferences/xlocal.mou.app.plist",
            "Preferences/ByHost/local.mou.app.notes.plist",
            "Preferences/ByHost/local.mou.app.helper.12345678-ABCD-1234-ABCD-1234567890AB.plist",
            "Caches/local.mou.app.other/x",
            "Caches/com.example.ExampleMouse/x",
            "HTTPStorages/local.mou.appx/x",
            "Saved Application State/com.example.ExampleMouse.savedState/x",
            "Logs/DiagnosticReports/mouse-2026-12-01-101010.ips",
            "Logs/DiagnosticReports/mou-notes.txt",
            "Containers/com.example.mou/x",
        ] {
            put(self.library().join(f), "not mou's");
        }
        // Another program called "mou" also writes reports that start with "mou".
        put(
            self.library().join("Logs/DiagnosticReports/mou-2026-11-01-101010.ips"),
            "{\"app_name\":\"mou\",\"bundleID\":\"com.mouapp.mou\"}\n{}",
        );
        app(&self.places.applications.join("ExampleMouse.app"), "com.example.ExampleMouse");
        app(&self.places.applications.join("mou editor.app"), "com.mouapp.mou");
        app(&self.places.home.join(".Trash/mou notes.app"), "com.example.notes");
        app(&self.places.home.join("Desktop/mou/dist/mou.app"), "local.mou.app");
        put(self.places.home.join("Desktop/mou/app/Cargo.toml"), "source");
    }

    fn add_mou(&self) {
        for f in [
            "Application Support/mou/config.toml",
            "Application Support/mou/history/a.toml",
            "Application Support/mou/update/pending.json",
            "Application Support/mou/update/ready",
            "Application Support/mou/update/mou.zip",
            "Application Support/mou/update/mou.app/Contents/MacOS/mou",
            "Preferences/local.mou.app.plist",
            "Preferences/ByHost/local.mou.app.12345678-ABCD-1234-ABCD-1234567890AB.plist",
            "Caches/local.mou.app/Cache.db",
            "HTTPStorages/local.mou.app/x",
            "HTTPStorages/local.mou.app.binarycookies",
            "WebKit/local.mou.app/x",
            "Saved Application State/local.mou.app.savedState/x",
            "Containers/local.mou.app/x",
            "Application Scripts/local.mou.app/x",
        ] {
            put(self.library().join(f), "mou's");
        }
        for f in ["mou-2026-12-01-101010.ips", "Retired/mou-2026-11-30-101010.ips"] {
            put(
                self.library().join("Logs/DiagnosticReports").join(f),
                "{\"app_name\":\"mou\", \"bundleID\": \"local.mou.app\"}\n{}",
            );
        }
        app(&self.places.applications.join("mou.app"), "local.mou.app");
        app(&self.places.home.join(".Trash/mou 10.20.30.app"), "local.mou.app");
        put(self.places.temporary[0].join("local.mou.app/x"), "mou's");
    }
}

fn has(r: &[String], part: &str) -> bool {
    r.iter().any(|l| l.contains(part))
}

fn device(name: &str) -> Identity {
    Identity { vendor: 0x046d, product: 2, name: name.into(), serial: None, location: None }
}

#[test]
fn only_files_of_mou_are_deleted() {
    let h = Home::new("only");
    h.add_lookalikes();
    let others = all_files(&h.root);
    h.add_mou();
    let r = uninstall(&h.places, &mut Fake::default());
    assert_eq!(r.remaining, Vec::<String>::new());
    let left = all_files(&h.root);
    let lost: Vec<_> = others.difference(&left).collect();
    assert!(lost.is_empty(), "deleted by mistake: {lost:?}");
    // Shared folders such as Library/Caches stay, but no file may.
    let extra: Vec<_> = left.difference(&others).filter(|p| !h.root.join(p).is_dir()).collect();
    assert!(extra.is_empty(), "left over: {extra:?}");
    assert!(has(&r.notes, "project folder is still there") && has(&r.notes, "Time Machine"));
}

#[test]
fn the_order_keeps_every_step_possible() {
    let h = Home::new("order");
    h.add_mou();
    let mut sys = Fake::default();
    uninstall(&h.places, &mut sys);
    // The login item is unregistered while the app still exists.
    assert_eq!(sys.log[..4], ["quit", "restore", "login true", "permissions"]);
    assert!(sys.log.contains(&"forget mou.app".to_string()));
}

#[test]
fn it_can_run_again_and_after_an_interruption() {
    let h = Home::new("again");
    h.add_mou();
    // As if the first run had stopped in the middle.
    delete(&h.places.home, &h.places.data()).unwrap();
    for _ in 0..2 {
        let r = uninstall(&h.places, &mut Fake::default());
        assert!(r.is_clean(), "{}", r.text());
    }
}

#[test]
fn links_are_not_followed() {
    let h = Home::new("links");
    let precious = h.root.join("precious");
    put(precious.join("photo.jpg"), "precious");
    // The data folder itself is a link, one lies inside of another folder, and one replaces the app.
    std::fs::create_dir_all(h.library().join("Application Support")).unwrap();
    symlink(&precious, h.places.data()).unwrap();
    std::fs::create_dir_all(h.library().join("Caches/local.mou.app")).unwrap();
    symlink(&precious, h.library().join("Caches/local.mou.app/link")).unwrap();
    app(&precious.join("real.app"), "local.mou.app");
    std::fs::create_dir_all(&h.places.applications).unwrap();
    symlink(precious.join("real.app"), h.places.applications.join("mou.app")).unwrap();
    // A whole parent folder leads somewhere else.
    put(precious.join("WebKit/local.mou.app/x"), "precious");
    symlink(precious.join("WebKit"), h.library().join("WebKit")).unwrap();

    let before = all_files(&precious);
    let r = uninstall(&h.places, &mut Fake::default());
    assert_eq!(all_files(&precious), before);
    assert!(h.places.data().symlink_metadata().is_err(), "the link itself is gone");
    assert!(h.library().join("Caches/local.mou.app").symlink_metadata().is_err());
    assert!(has(&r.remaining, "WebKit/local.mou.app"), "a refused path is reported");
}

#[test]
fn unsafe_paths_are_refused() {
    let h = Home::new("unsafe");
    let home = &h.places.home;
    put(home.join("file"), "x");
    for p in [
        home.clone(),
        home.join(".."),
        home.join("Library/../file"),
        PathBuf::from("/"),
        h.root.clone(),
        h.root.join("elsewhere"),
    ] {
        assert!(delete(home, &p).is_err(), "{}", p.display());
    }
    assert!(delete(Path::new("/"), &h.root.join("elsewhere")).is_err());
    assert!(home.join("file").exists());
}

#[test]
fn a_dry_run_lists_everything_and_deletes_nothing() {
    let h = Home::new("dry");
    h.add_lookalikes();
    h.add_mou();
    let (mut j, _) = Journal::open(&h.places.data().join("originals.json"));
    j.before_pointer_change(&device("Test Mouse"), 5, "resolution", 1, 2).unwrap();
    let before = all_files(&h.root);
    let text = describe(&Plan::new(&h.places), &[&j], h.places.project.as_deref());
    for s in [
        "Test Mouse",
        "Application Support/mou (",
        "mou.app (the app)",
        "crash report",
        "The project folder stays",
    ] {
        assert!(text.contains(s), "{s}\n{text}");
    }
    assert!(!text.contains("dist/mou.app"), "the project folder is not on the list");
    assert_eq!(all_files(&h.root), before);
}

#[test]
fn nothing_is_deleted_while_mou_still_runs() {
    let h = Home::new("running");
    h.add_mou();
    let before = all_files(&h.root);
    let r = uninstall(&h.places, &mut Fake { quits: false, ..Default::default() });
    assert!(!r.is_clean());
    assert_eq!(all_files(&h.root), before);
}

#[test]
fn problems_are_reported_and_the_rest_continues() {
    let h = Home::new("problems");
    h.add_mou();
    let (mut j, _) = Journal::open(&h.places.data().join("originals-hardware.json"));
    j.before_hardware_change(&device("Far Mouse"), 1, "dpi", 800, 1600).unwrap();
    let mut sys = Fake { permissions: Err("tccutil failed".into()), ..Default::default() };
    let r = uninstall(&h.places, &mut sys);
    assert!(has(&r.remaining, "Far Mouse") && has(&r.remaining, "tccutil failed"));
    assert!(sys.log.contains(&"open settings".to_string()));
    assert!(!h.places.data().exists() && !h.places.applications.join("mou.app").exists());
}

#[test]
fn an_app_that_cannot_be_checked_is_reported() {
    use std::os::unix::fs::PermissionsExt;
    let h = Home::new("locked");
    let hidden = h.places.home.join(".Trash/mou.app");
    app(&hidden, "local.mou.app");
    let lock = |mode| std::fs::set_permissions(&hidden, std::fs::Permissions::from_mode(mode)).unwrap();
    lock(0o000);
    let r = uninstall(&h.places, &mut Fake::default());
    lock(0o755);
    assert!(has(&r.remaining, ".Trash/mou.app") && hidden.exists(), "{}", r.text());
}

#[test]
fn files_that_macos_writes_late_are_deleted_too() {
    let h = Home::new("late");
    put(h.places.data().join("config.toml"), "mou's");
    let late = h.library().join("Preferences/local.mou.app.plist");
    let r = uninstall(&h.places, &mut Fake { late: Some(late.clone()), ..Default::default() });
    assert!(r.is_clean() && !late.exists(), "{}", r.text());
}
