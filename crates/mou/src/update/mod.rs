//! Update checks and handoff. Only the main thread owns the schedule and asks questions.
//! Downloads, unpacking and code signature checks run on a worker, never on the event thread.
mod install;
mod package;

use crate::app::{App, act};
use install::Install;
pub use install::{RELAUNCH, acknowledge, installed_here};
use mou_core::text::{self, Lang, t};
use mou_core::tf;
use mou_core::types::{MS, Ns, SEC};
use mou_store::{Paths, log, state::Content};
use mou_sys::{runloop::Timer, time, ui};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::process::Child;
use std::time::{SystemTime, UNIX_EPOCH};

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const HOUR: u64 = 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    Package(package::Error),
    Location,
    Volume,
    Disk,
    Interrupted,
    Launch,
    Permission,
    Write,
    Rollback,
    Worker,
}
impl From<package::Error> for Failure {
    fn from(e: package::Error) -> Self {
        Self::Package(e)
    }
}
impl Failure {
    fn message(self) -> &'static str {
        use package::Error::*;
        match self {
            Self::Package(Network) => {
                t("Could not reach GitHub. Check your internet connection and try again.")
            }
            Self::Package(Http) => t("GitHub could not provide the update. Try again later."),
            Self::Package(Invalid) => t("The download is damaged or incomplete. Try again."),
            Self::Package(Signature) => {
                t("The app does not have mou’s original signature. The update was cancelled.")
            }
            Self::Package(Version) => t("The version in the app does not match the update."),
            Self::Disk | Self::Package(Disk) => {
                t("Could not save the update. Check free space and write access to mou’s data folder.")
            }
            Self::Location => t("Open the installed copy of mou from its original location and try again."),
            Self::Volume => {
                t("Move mou to a writable folder on the same disk as your home folder and open it there.")
            }
            Self::Write => t(
                "macOS could not replace mou. Check write access and free space in the folder containing the app.",
            ),
            Self::Permission => {
                t("The new version did not keep its permission. The previous version is still running.")
            }
            Self::Launch => t("The new version could not start. The previous version is still running."),
            Self::Rollback => t(
                "macOS could not put the previous version back. Both copies were kept. Open mou from its original location.",
            ),
            Self::Interrupted => t("The update was interrupted. You can check again in Settings."),
            Self::Worker => t("Could not start the update. Try again later."),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Checking,
    Downloading,
    Waiting,
    Verifying,
    Opening,
}

struct Launch {
    install: Install,
    child: Child,
    deadline: Ns,
}

pub(crate) struct Updates {
    dir: PathBuf,
    phase: Cell<Phase>,
    automatic: Cell<bool>,
    result: RefCell<Option<String>>,
    prepared: RefCell<Option<Install>>,
    launching: RefCell<Option<Launch>>,
    timer: Timer,
}

impl Updates {
    pub fn new(paths: &Paths) -> Self {
        Self {
            dir: paths.data.join("update"),
            phase: Cell::new(Phase::Idle),
            automatic: Cell::new(false),
            result: RefCell::default(),
            prepared: RefCell::default(),
            launching: RefCell::default(),
            timer: Timer::new(|| act(App::update_tick)),
        }
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn due_in(state: &Content, interval: u64, now: u64) -> u64 {
    if state.last_update_check > now || state.retry_update_at > now.saturating_add(24 * HOUR) {
        return 0;
    }
    if state.retry_update_at > 0 {
        return state.retry_update_at.saturating_sub(now);
    }
    if state.last_update_check == 0 {
        return 0;
    }
    state.last_update_check.saturating_add(interval).saturating_sub(now)
}

/// How long to wait after a check that did not work. Something wrong at GitHub does not go away as fast as a bad connection.
fn retry_after(e: Failure) -> u64 {
    if e == Failure::Package(package::Error::Network) { HOUR } else { 24 * HOUR }
}

fn notice(title: &str, detail: &str) {
    ui::alert(title, detail, &[t("OK")], false, None);
}

impl App {
    /// Says how a check ended: next to its button if that is on screen, and otherwise in a message.
    fn say(&self, title: &str, detail: &str) {
        if !self.interface.shows_updates() {
            return notice(title, detail);
        }
        self.updates.result.replace(Some(format!("{title}. {detail}")));
        self.refresh();
    }

    /// How the last check ended, as long as nothing new has started.
    pub fn update_result(&self) -> Option<String> {
        self.updates.result.borrow().clone()
    }

    pub fn update_status_text(&self) -> String {
        match self.updates.phase.get() {
            Phase::Idle => "",
            Phase::Checking => t("Checking for updates…"),
            Phase::Downloading => t("Downloading the update…"),
            Phase::Waiting => t("Waiting for you to release the mouse buttons…"),
            Phase::Verifying => t("Verifying the update…"),
            Phase::Opening => t("Restarting mou…"),
        }
        .into()
    }

    #[cfg(debug_assertions)]
    pub(crate) fn pretend_phase(&self, name: &str) {
        self.updates.phase.set(match name {
            "checking" => Phase::Checking,
            "downloading" => Phase::Downloading,
            "waiting" => Phase::Waiting,
            "verifying" => Phase::Verifying,
            "opening" => Phase::Opening,
            _ => return,
        });
    }

    fn phase(&self, next: Phase) {
        self.updates.phase.set(next);
        self.updates.result.replace(None);
        self.schedule_update();
        self.refresh();
    }

    fn enabled(&self) -> bool {
        // Snapshots, rehearsals and test homes must never contact GitHub on their own.
        let isolated = std::env::var_os("MOU_HOME").is_some();
        #[cfg(feature = "update-test")]
        let isolated = isolated && std::env::var_os("MOU_UPDATE_URL").is_none();
        !isolated && self.config().general.check_updates && self.store.borrow().error().is_none()
    }

    pub(crate) fn resume_updates(&self) {
        #[cfg(feature = "update-test")]
        if std::env::var_os("MOU_HOME").is_some() && std::env::var_os("MOU_TEST_HOLD").is_some() {
            use crate::threads::events::Message;
            use mou_core::types::DeviceId;
            let events = self.events.clone();
            events.send(Message::Control(DeviceId(777), 0x00c3, true));
            std::thread::spawn(move || {
                let start = time::now();
                if std::env::var_os("MOU_TEST_LATENCY").is_some() {
                    crate::rehearsal::during_update(&events);
                }
                let delay = (5 * SEC).saturating_sub(time::now() - start);
                std::thread::sleep(std::time::Duration::from_nanos(delay));
                events.send(Message::Control(DeviceId(777), 0x00c3, false));
            });
        }
        match install::recover(&self.updates.dir) {
            Ok(true) => {
                log::line("update: installed");
                notice(&tf!("mou was updated to {}", CURRENT), t("Your settings are unchanged."));
            }
            Err(e) => self.failed(e),
            Ok(false) => {}
        }
        #[cfg(feature = "update-test")]
        if std::env::var_os("MOU_HOME").is_some() && std::env::var_os("MOU_TEST_MANUAL").is_some() {
            return self.check_updates();
        }
        self.schedule_update();
    }

    /// Recalculate against wall time after wake and when the user changes a preference.
    pub(crate) fn schedule_update(&self) {
        let delay = match self.updates.phase.get() {
            Phase::Idle if self.enabled() => {
                let interval = self.config().general.update_interval.seconds();
                let wait = due_in(self.state.borrow().content(), interval, now());
                #[cfg(feature = "update-test")]
                if std::env::var_os("MOU_HOME").is_some() && wait == 0 {
                    return self.updates.timer.set(Some(time::now() + 300 * MS));
                }
                Some(wait.clamp(15, HOUR) * SEC)
            }
            Phase::Waiting => Some(500 * MS),
            Phase::Opening => Some(150 * MS),
            _ => None,
        };
        self.updates.timer.set(delay.map(|d| time::now() + d));
    }

    fn update_tick(&self) {
        match self.updates.phase.get() {
            Phase::Idle if self.enabled() => {
                let interval = self.config().general.update_interval.seconds();
                if due_in(self.state.borrow().content(), interval, now()) == 0 {
                    self.check(true);
                } else {
                    self.schedule_update();
                }
            }
            Phase::Waiting => self.try_install(),
            Phase::Opening => self.wait_for_launch(),
            _ => {}
        }
    }

    /// The manual check always answers, even for a version the user skipped.
    pub fn check_updates(&self) {
        self.check(false)
    }

    fn check(&self, automatic: bool) {
        if self.updates.phase.get() != Phase::Idle {
            return;
        }
        self.updates.automatic.set(automatic);
        self.phase(Phase::Checking);
        self.work(move || package::check().map_err(Failure::from), Self::checked);
    }

    fn work<T: Send + 'static>(
        &self,
        job: impl FnOnce() -> Result<T, Failure> + Send + 'static,
        done: fn(&App, Result<T, Failure>),
    ) {
        if std::thread::Builder::new()
            .name("mou.update".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
                    .unwrap_or(Err(Failure::Worker));
                mou_sys::runloop::on_main_loop(move || act(|app| done(app, result)));
            })
            .is_err()
        {
            self.failed(Failure::Worker);
        }
    }

    fn failed(&self, e: Failure) {
        let checking = self.updates.phase.get() == Phase::Checking;
        log::line(&format!("update: {e:?}"));
        self.phase(Phase::Idle);
        // Nobody asked for a check in the background, so nobody needs to hear that it did not work. The next one follows.
        if checking && self.updates.automatic.get() {
            return;
        }
        let title = if checking { t("Could not check for updates") } else { t("Could not update mou") };
        self.say(title, e.message());
    }

    fn remember(&self, change: impl FnOnce(&mut Content)) -> bool {
        let result = self.state.borrow_mut().change(change);
        if result.is_err() {
            self.failed(Failure::Disk);
            return false;
        }
        true
    }

    fn checked(&self, result: Result<package::Release, Failure>) {
        let auto = self.updates.automatic.get();
        if auto && !self.enabled() {
            return self.phase(Phase::Idle);
        }
        if !self.remember(|s| {
            s.last_update_check = now();
            s.retry_update_at = result.as_ref().err().map_or(0, |e| now() + retry_after(*e));
        }) {
            return;
        }
        let r = match result {
            Ok(r) => r,
            Err(e) => return self.failed(e),
        };
        if package::version(&r.version) <= package::version(CURRENT) {
            self.phase(Phase::Idle);
            if !auto {
                self.say(t("mou is up to date"), &tf!("You’re using mou {}.", CURRENT));
            }
            return;
        }
        if auto && self.state.borrow().content().skipped_update.as_ref() == Some(&r.version) {
            return self.phase(Phase::Idle);
        }
        let preset = self.config().general.install_updates;
        if !auto || !preset {
            let notes = if text::lang() == Lang::Vietnamese { &r.vi } else { &r.en };
            let (answer, install) = crate::ui::offer_update(CURRENT, &r.version, notes, preset);
            if install != preset {
                self.edit(|c| c.general.install_updates = install);
                if !self.flush_settings() {
                    return self.phase(Phase::Idle);
                }
            }
            if !self.remember(|s| {
                s.skipped_update = (answer == 2).then(|| r.version.clone());
                if answer == 1 {
                    s.retry_update_at = now() + 24 * HOUR;
                }
            }) {
                return;
            }
            if answer != 0 {
                return self.phase(Phase::Idle);
            }
            self.updates.automatic.set(false);
        }
        self.phase(Phase::Downloading);
        self.work(move || Install::stage(&r), Self::prepared);
    }

    fn prepared(&self, result: Result<Install, Failure>) {
        match result {
            Err(e) => self.failed(e),
            Ok(i) => {
                self.updates.prepared.replace(Some(i));
                self.phase(Phase::Waiting);
                self.try_install();
            }
        }
    }

    fn cancelled(&self) -> bool {
        self.updates.automatic.get() && (!self.enabled() || !self.config().general.install_updates)
    }

    fn try_install(&self) {
        if !self.cancelled() && !self.events.can_restart() {
            return self.schedule_update();
        }
        let Some(i) = self.updates.prepared.take() else { return };
        if self.cancelled() || !self.flush_settings() {
            return self.discard(i, None);
        }
        self.phase(Phase::Verifying);
        self.work(move || Ok((i.verify(), i)), Self::verified);
    }

    fn verified(&self, result: Result<(Result<(), Failure>, Install), Failure>) {
        let (check, i) = match result {
            Ok(pair) => pair,
            Err(e) => return self.failed(e),
        };
        if let Err(e) = check {
            return self.discard(i, Some(e));
        }
        if self.cancelled() {
            return self.discard(i, None);
        }
        if !self.events.can_restart() {
            self.updates.prepared.replace(Some(i));
            return self.phase(Phase::Waiting);
        }
        match i.launch() {
            Ok(child) => {
                self.updates.launching.replace(Some(Launch {
                    install: i,
                    child,
                    deadline: time::now() + 15 * SEC,
                }));
                self.phase(Phase::Opening);
            }
            Err(e) => self.discard(i, Some(e)),
        }
    }

    fn discard(&self, i: Install, why: Option<Failure>) {
        if why == Some(Failure::Rollback) {
            return self.failed(Failure::Rollback);
        }
        match i.discard().err().or(why) {
            Some(e) => self.failed(e),
            None => self.phase(Phase::Idle),
        }
    }

    fn wait_for_launch(&self) {
        let Some(mut launch) = self.updates.launching.take() else { return };
        let failure = match launch.install.ready() {
            Ok(true) if self.events.can_restart() => {
                // AppKit's normal termination path releases every press and restores the pointer
                // before dropping the lock that allows the new instance to start.
                log::line("update: restarting");
                return ui::quit();
            }
            Ok(true) => None,
            Ok(false)
                if time::now() >= launch.deadline
                    || !launch.child.try_wait().is_ok_and(|s| s.is_none_or(|s| s.success())) =>
            {
                Some(Failure::Launch)
            }
            Ok(false) => None,
            Err(e) => Some(e),
        };
        if let Some(e) = failure {
            let why = launch.install.rollback().err().unwrap_or(e);
            self.discard(launch.install, Some(why));
        } else {
            self.updates.launching.replace(Some(launch));
            self.schedule_update();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schedule_survives_restarts_interval_changes_and_clock_adjustments() {
        let now = 1_000_000;
        let mut state = Content::default();
        assert_eq!(due_in(&state, 7 * 24 * HOUR, now), 0);
        state.last_update_check = now - 2 * 24 * HOUR;
        assert_eq!(due_in(&state, 24 * HOUR, now), 0);
        assert_eq!(due_in(&state, 7 * 24 * HOUR, now), 5 * 24 * HOUR);
        assert_eq!(due_in(&state, 30 * 24 * HOUR, now), 28 * 24 * HOUR);
        state.last_update_check = now + 1;
        assert_eq!(due_in(&state, 24 * HOUR, now), 0);
        state.retry_update_at = now + 100 * HOUR;
        assert_eq!(due_in(&state, 30 * 24 * HOUR, now), 0);
        state.last_update_check = now;
        state.retry_update_at = now + HOUR;
        assert_eq!(due_in(&state, 30 * 24 * HOUR, now), HOUR);
        assert_eq!(due_in(&state, 30 * 24 * HOUR, now + HOUR), 0);
        // After any failure, the next try comes within a day, also with a long interval.
        for e in [
            Failure::Package(package::Error::Network),
            Failure::Package(package::Error::Http),
            Failure::Worker,
        ] {
            state.retry_update_at = now + retry_after(e);
            assert!((HOUR..=24 * HOUR).contains(&due_in(&state, 30 * 24 * HOUR, now)));
        }
    }
}
