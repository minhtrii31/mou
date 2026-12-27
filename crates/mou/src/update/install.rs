//! Keep the previous app until Launch Services has actually started the replacement.
use super::{CURRENT, Failure, package};
use mou_store::Paths;
use mou_sys::{exchange, permission};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

pub const RELAUNCH: &str = "--finish-update";

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Identity(u64, u64);

fn identity(path: &Path) -> Option<Identity> {
    let m = path.symlink_metadata().ok()?;
    m.is_dir().then(|| Identity(m.dev(), m.ino()))
}

#[derive(Serialize, Deserialize)]
struct Pending {
    previous: Identity,
    next: Identity,
    version: String,
    had_permission: bool,
}

impl Pending {
    fn read(dir: &Path) -> Option<Self> {
        if !dir.symlink_metadata().ok()?.is_dir() {
            return None;
        }
        serde_json::from_slice(&fs::read(dir.join("pending.json")).ok()?).ok()
    }

    fn matches(&self, app: &Path) -> bool {
        self.version == CURRENT && identity(app) == Some(self.next)
    }
}

fn paths() -> Option<(PathBuf, PathBuf)> {
    let dir = Paths::from_env()?.data.canonicalize().ok()?.join("update");
    let app = crate::ui::bundle()?.canonicalize().ok()?;
    (!app.starts_with(&dir)).then_some((dir, app))
}

pub fn installed_here() -> bool {
    paths().is_some_and(|(dir, app)| Pending::read(&dir).is_some_and(|p| p.matches(&app)))
}

/// Called before waiting for the settings lock. Only a replacement at the right path can acknowledge.
pub fn acknowledge() -> bool {
    let Some((dir, app)) = paths() else { return false };
    let Some(p) = Pending::read(&dir) else { return false };
    if !p.matches(&app) {
        return false;
    }
    let ok = !p.had_permission || permission::is_granted();
    let pid = if ok { std::process::id() } else { 0 };
    mou_store::write_atomically(&dir.join("ready"), pid.to_string().as_bytes()).is_ok() && ok
}

/// A folder private to the user on the same volume as the app. No path from the network or
/// the journal is ever used as a destination, or as a path to delete.
pub(super) struct Install {
    dir: PathBuf,
    app: PathBuf,
    pending: Pending,
}

fn clean(dir: &Path) -> Result<(), Failure> {
    match dir.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Ok(m) if m.is_dir() => {
            // Refuse to take over an unrelated folder that was already named update.
            for entry in fs::read_dir(dir).map_err(|_| Failure::Disk)? {
                let entry = entry.map_err(|_| Failure::Disk)?;
                if !matches!(
                    entry.file_name().to_str(),
                    Some(
                        "mou.app"
                            | "mou.zip"
                            | "pending.json"
                            | "pending.json.new"
                            | "ready"
                            | "ready.new"
                            // The Finder leaves this behind in every folder it has shown.
                            | ".DS_Store"
                    )
                ) {
                    return Err(Failure::Location);
                }
            }
            fs::remove_dir_all(dir).map_err(|_| Failure::Disk)
        }
        _ => Err(Failure::Disk),
    }
}

/// A prior run may have stopped just before or just after the exchange. Either way the app at
/// the original path is complete. Only discard the other copy once this one has started.
pub(super) fn recover(dir: &Path) -> Result<bool, Failure> {
    if !dir.try_exists().map_err(|_| Failure::Disk)? {
        return Ok(false);
    }
    let (expected, app) = paths().ok_or(Failure::Location)?;
    if dir.canonicalize().ok().as_ref() != Some(&expected) {
        return Err(Failure::Location);
    }
    // Neither identity matches if someone installed mou by hand in the meantime. The copy that runs
    // now works, so the leftovers can go. Keeping them would block every later update.
    let success = Pending::read(dir).is_some_and(|p| p.matches(&app));
    clean(dir)?;
    if success { Ok(true) } else { Err(Failure::Interrupted) }
}

impl Install {
    pub fn stage(release: &package::Release) -> Result<Self, Failure> {
        let (dir, app) = paths().ok_or(Failure::Location)?;
        let previous = identity(&app).ok_or(Failure::Location)?;
        if identity(dir.parent().ok_or(Failure::Location)?).is_none_or(|d| d.0 != previous.0) {
            return Err(Failure::Volume);
        }
        // Also refuse an unsigned, re-signed or separately replaced installation.
        package::verify(&app, CURRENT)?;
        fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|_| Failure::Disk)?;
        let result = (|| {
            package::prepare(release, &dir)?;
            let next = identity(&dir.join("mou.app")).ok_or(Failure::Disk)?;
            let pending = Pending {
                previous,
                next,
                version: release.version.clone(),
                had_permission: permission::is_granted(),
            };
            let data = serde_json::to_vec(&pending).map_err(|_| Failure::Disk)?;
            mou_store::write_atomically(&dir.join("pending.json"), &data).map_err(|_| Failure::Disk)?;
            File::open(&dir).and_then(|d| d.sync_all()).map_err(|_| Failure::Disk)?;
            Ok(Self { dir: dir.clone(), app, pending })
        })();
        if result.is_err() {
            clean(&dir)?;
        }
        result
    }

    pub fn discard(self) -> Result<(), Failure> {
        if identity(&self.app) != Some(self.pending.previous) {
            return Err(Failure::Location);
        }
        clean(&self.dir)
    }

    fn staged(&self) -> PathBuf {
        self.dir.join("mou.app")
    }

    /// Check again after any long drag or pause, immediately before committing.
    pub fn verify(&self) -> Result<(), Failure> {
        if package::version(&self.pending.version) <= package::version(CURRENT) {
            return Err(package::Error::Version.into());
        }
        package::verify(&self.staged(), &self.pending.version)?;
        Ok(())
    }

    pub fn launch(&self) -> Result<Child, Failure> {
        let staged = self.staged();
        if identity(&self.app) != Some(self.pending.previous) || identity(&staged) != Some(self.pending.next)
        {
            return Err(Failure::Location);
        }
        exchange::swap(&self.app, &staged).map_err(|_| Failure::Write)?;
        #[cfg(feature = "update-test")]
        if std::env::var_os("MOU_TEST_INTERRUPT").is_some() && std::env::var_os("MOU_HOME").is_some() {
            std::process::exit(1);
        }
        let mut open = Command::new("/usr/bin/open");
        open.args(["-gn"]);
        if let Some(home) = std::env::var_os("MOU_HOME") {
            let mut pair = std::ffi::OsString::from("MOU_HOME=");
            pair.push(home);
            open.arg("--env").arg(pair);
        }
        #[cfg(feature = "update-test")]
        if std::env::var_os("MOU_TEST_OPEN_FAILURE").is_some() && std::env::var_os("MOU_HOME").is_some() {
            open = Command::new("/usr/bin/false");
        }
        match open.arg(&self.app).args(["--args", RELAUNCH]).spawn() {
            Ok(child) => Ok(child),
            Err(_) => {
                self.rollback()?;
                Err(Failure::Launch)
            }
        }
    }

    pub fn ready(&self) -> Result<bool, Failure> {
        let Ok(s) = fs::read_to_string(self.dir.join("ready")) else { return Ok(false) };
        match s.parse::<i32>() {
            Ok(0) => Err(Failure::Permission),
            Ok(pid)
                if pid > 0
                    && pid.cast_unsigned() != std::process::id()
                    && mou_sys::app::executable(pid).and_then(|path| fs::canonicalize(path).ok())
                        == Some(self.app.join("Contents/MacOS/mou")) =>
            {
                Ok(true)
            }
            _ => Err(Failure::Launch),
        }
    }

    pub fn rollback(&self) -> Result<(), Failure> {
        let staged = self.staged();
        if identity(&self.app) != Some(self.pending.next) || identity(&staged) != Some(self.pending.previous)
        {
            return Err(Failure::Rollback);
        }
        exchange::swap(&self.app, &staged).map_err(|_| Failure::Rollback)
    }
}
