//! The center of the app, on the main thread: decides whether mou works, and keeps settings, devices, and
//! threads in step.

use crate::threads::actions::{self, Request};
use crate::threads::drivers::{self, Drivers, Hardware, Wanted};
use crate::threads::events::{self, Events, Message};
use crate::threads::{News, hover, mouse};
use crate::ui::{Interface, menu, setup};
use mou_core::config::{Config, DeviceMatch, Language, OrSystem, Rule, When};
use mou_core::engine::Trace;
use mou_core::hidpp::Battery;
use mou_core::keys::Combo;
use mou_core::resolve::{Context, Resolved, active_profile, next_profile, resolve};
use mou_core::text::{self, Lang, t};
use mou_core::tf;
use mou_core::types::{AppInfo, DeviceId, DeviceInfo, DeviceKind, MS, Ns, SEC};
use mou_store::config::{Loaded, Store};
use mou_store::journal::{Identity, Journal};
use mou_store::state::State;
use mou_store::{Paths, log, undo};
use mou_sys::MainThreadMarker;
use mou_sys::battery::{self, BluetoothBattery};
use mou_sys::display::Display;
use mou_sys::hid::{Devices, MouseInput, Property, Watcher};
use mou_sys::hotkey::HotKeys;
use mou_sys::keymap::KeyMap;
use mou_sys::runloop::Timer;
use mou_sys::ui::Event;
use mou_sys::{app as running, display, guard, permission, prefs, tap, time, ui};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Sender;

/// Why mou works, or why not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Starting,
    Active,
    Paused,
    /// Paused because mou crashed several times.
    PausedAfterCrashes,
    NoPermission,
    /// The permission is there, but macOS only accepts it after a restart of mou.
    NeedsRestart,
    Broken,
}

impl Status {
    pub fn text(self) -> &'static str {
        match self {
            Self::Starting => t("Starting…"),
            Self::Active => t("mou is on"),
            Self::Paused => t("mou is paused"),
            Self::PausedAfterCrashes => t("mou is paused, because it ended unexpectedly several times"),
            Self::NoPermission => t("mou needs your permission"),
            Self::NeedsRestart => t("mou has to restart once"),
            Self::Broken => t("mou is off after an internal error"),
        }
    }
}

#[derive(Clone)]
pub struct Mouse {
    pub id: DeviceId,
    pub info: DeviceInfo,
    pub battery: Option<Battery>,
}

#[derive(Default)]
struct InputSession {
    inactive: Cell<bool>,
    observers: RefCell<Vec<MouseInput>>,
    /// Whether the observers report movement, too.
    motion: Cell<bool>,
}

impl InputSession {
    fn enabled(&self, status: Status) -> bool {
        status == Status::Active && !self.inactive.get()
    }
}

pub struct App {
    pub store: RefCell<Store>,
    journal: RefCell<Journal>,
    pub state: RefCell<State>,
    /// Changed in the interface, used already, but not written yet.
    unsaved: RefCell<Option<Arc<Config>>>,

    pub(crate) updates: crate::update::Updates,
    pub events: Events,
    actions: Sender<Request>,
    hover: Sender<hover::Message>,
    drivers: Drivers,

    status: Cell<Status>,
    /// Set when the first windows are open. From then on, they follow the status.
    launched: Cell<bool>,
    paused: Cell<Option<Status>>,
    /// Set while the permission is there but the taps do not work.
    taps_failed: Cell<bool>,
    /// How fast macOS repeats keys, as the event thread knows it.
    repeat: Cell<(Ns, Ns)>,
    /// The choice that the texts follow now.
    language: Cell<Language>,

    devices: RefCell<Devices>,
    input: InputSession,
    pub hardware: RefCell<Vec<Hardware>>,
    batteries: RefCell<HashMap<DeviceId, Battery>>,
    bluetooth: RefCell<Option<BluetoothBattery>>,
    displays: RefCell<Vec<Display>>,
    display: RefCell<Option<Arc<str>>>,
    front: RefCell<Option<AppInfo>>,
    profile: RefCell<Option<Arc<str>>>,
    /// The device whose pointer a mapping slows now; `None` inside means every mouse.
    slow: Cell<Option<Option<DeviceId>>>,
    other_app: RefCell<Option<String>>,

    hotkeys: Option<HotKeys>,
    /// The shortcuts that macOS knows now.
    shortcuts: RefCell<Vec<(u32, Combo)>>,
    pub failed_shortcuts: RefCell<Vec<Combo>>,
    pub interface: Interface,
    pub traces: RefCell<VecDeque<Trace>>,
    /// Things that did not work, newest last.
    pub problems: RefCell<VecDeque<String>>,

    /// Devices that only exist in pictures.
    #[cfg(debug_assertions)]
    pretended: RefCell<Option<Vec<Mouse>>>,
    #[cfg(debug_assertions)]
    pretended_status: Cell<bool>,

    timers: Timers,
    _watcher: Option<Watcher>,
    mtm: MainThreadMarker,
}

struct Timers {
    save: Timer,
    devices: Timer,
    /// Looks for the permission while it is missing.
    permission: Timer,
    stable: Timer,
    battery: Timer,
    /// Looks for other apps that change the mouse.
    others: Timer,
}

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

/// The app. `None` before it has started and after it has ended.
pub fn app() -> Option<Rc<App>> {
    APP.with(|a| a.borrow().clone())
}

/// Runs `f` with the app, if there is one.
pub fn with<T>(f: impl FnOnce(&App) -> T) -> Option<T> {
    app().map(|a| f(&a))
}

/// Like [`with`], for closures that must not return anything.
pub fn act(f: impl FnOnce(&App)) {
    with(f);
}

const PANIC_SHORTCUT: u32 = 0;
const BATTERY_INTERVAL: Ns = 300 * SEC;

/// Handles news from macOS. The first one creates the app.
pub fn on_event(e: Event) {
    if e == Event::Started {
        return start();
    }
    let Some(a) = app() else { return };
    match e {
        Event::Started => {}
        Event::Reopened => a.interface.reopen(&a),
        Event::Quitting => a.quit(),
        Event::WillSleep => {
            // A button that is released during sleep would otherwise stay down.
            log::line("sleep");
            a.events.send(Message::ReleaseAll);
        }
        Event::DidWake => {
            log::line("wake");
            a.schedule_update();
            a.timers.devices.set(Some(time::now() + SEC));
            a.set_displays();
            a.read_key_repeat();
            a.update_status();
        }
        Event::SessionInactive | Event::SessionActive => {
            a.input.inactive.set(e == Event::SessionInactive);
            a.update_input();
            if e == Event::SessionActive {
                // Another user has their own pointer speed.
                a.timers.devices.set(Some(time::now() + SEC));
            }
        }
        Event::FrontAppChanged => {
            // The pointer may be over another window now without having moved.
            a.events.send(Message::Look);
            // macOS does not announce it, but nobody can change it without going to System Settings and back.
            a.read_key_repeat();
            a.front_app_changed();
        }
        Event::AppsChanged => {
            let _ = a.hover.send(hover::Message::AppsChanged);
            a.update_status();
            // The lists of running apps.
            a.refresh();
            // A new app needs a moment until it changes events.
            a.timers.others.set(Some(time::now() + 3 * SEC));
        }
        Event::ScreensChanged => a.set_displays(),
        Event::KeyboardLayoutChanged => a.set_keyboard(),
        Event::ScrollDirectionChanged => a.events.send(Message::Natural(prefs::natural_scrolling())),
        Event::AccessibilityChanged => {
            // At once, because taps without permission can hold up the whole Mac. And again, because the
            // answer of macOS can be old for a moment.
            a.update_status();
            a.timers.permission.set(Some(time::now() + 300 * MS));
        }
    }
}

fn start() {
    let mtm = MainThreadMarker::new().expect("events arrive on the main thread");
    let Some(paths) = Paths::from_env() else {
        return fail(t("The home folder is unknown."));
    };
    if ui_bundle_is_temporary() {
        translate(Language::System);
        return fail(t(
            "macOS runs mou from a temporary place, where it cannot keep its permission. Move mou to the Applications folder in the Finder and open it there.",
        ));
    }
    log::start(&paths.log());
    log::line(&format!("start: version {}", env!("CARGO_PKG_VERSION")));
    let store = match Store::open(paths.clone()) {
        Ok(s) => s,
        Err(e) => return fail(&e),
    };
    translate(store.config().general.language);
    if let Some(e) = store.error() {
        log::line(&format!("config: error in line {}, using the last valid settings", e.line));
    }
    let (journal, problem) = Journal::open(&paths.journal());
    let mut state = State::open(&paths.state());
    let crashed = state.started();

    let tell = Arc::new(|n: News| {
        ui::on_main(move || {
            with(|a| a.news(n));
        });
    });
    let actions = actions::start(tell.clone());
    let hover = hover::start();
    let repeat = prefs::key_repeat();
    let events = events::start(store.config().clone(), repeat, tell.clone(), actions.clone(), hover.clone());
    let _ = actions.send(Request::Events(events.clone()));
    let _ = hover.send(hover::Message::Events(events.clone()));
    let drivers = drivers::start(paths.hardware_journal(), tell, events.clone());
    watch_config(&paths);

    let later = |f: fn(&App)| Timer::new(move || act(f));
    let a = Rc::new(App {
        journal: RefCell::new(journal),
        state: RefCell::new(state),
        unsaved: RefCell::new(None),
        events,
        updates: crate::update::Updates::new(&paths),
        actions,
        hover,
        drivers,
        status: Cell::new(Status::Starting),
        launched: Cell::new(false),
        paused: Cell::new(crashed.then_some(Status::PausedAfterCrashes)),
        taps_failed: Cell::new(false),
        repeat: Cell::new(repeat),
        language: Cell::new(store.config().general.language),
        devices: RefCell::new(Devices::scan()),
        input: InputSession::default(),
        hardware: RefCell::default(),
        batteries: RefCell::default(),
        bluetooth: RefCell::new(None),
        displays: RefCell::default(),
        display: RefCell::new(None),
        front: RefCell::new(running::frontmost().map(|(_, a)| a)),
        profile: RefCell::new(None),
        slow: Cell::new(None),
        other_app: RefCell::default(),
        hotkeys: HotKeys::new(mtm, |id| act(|a| a.shortcut(id))),
        shortcuts: RefCell::default(),
        failed_shortcuts: RefCell::default(),
        interface: Interface::default(),
        traces: RefCell::default(),
        problems: RefCell::new(problem.into_iter().collect()),
        #[cfg(debug_assertions)]
        pretended: RefCell::new(None),
        #[cfg(debug_assertions)]
        pretended_status: Cell::new(false),
        timers: Timers {
            save: later(|a| a.save_now()),
            devices: later(App::rescan),
            permission: later(App::update_status),
            stable: later(|a| a.state.borrow_mut().stable()),
            battery: later(App::read_batteries).with_leeway(BATTERY_INTERVAL / 10),
            others: later(App::look_for_other_apps),
        },
        _watcher: Watcher::new(|| {
            // Several interfaces of one receiver appear one after the other.
            with(|a| a.timers.devices.set(Some(time::now() + 300 * MS)));
        }),
        store: RefCell::new(store),
        mtm,
    });
    APP.with(|s| *s.borrow_mut() = Some(a.clone()));
    a.timers.stable.set(Some(time::now() + 30 * SEC));
    a.events.send(Message::Natural(prefs::natural_scrolling()));
    a.set_keyboard();
    a.set_displays();
    for (id, info) in a.devices.borrow().list() {
        a.events.send(Message::Added(id, info.clone()));
    }
    a.config_changed();
    a.update_status();
    a.look_for_other_apps();
    a.read_batteries();
    mou_sys::runloop::on_main_loop(|| act(App::resume_updates));
    a.launched.set(true);
    let by_user = setup::is_by_user();
    if setup::is_missing(a.status.get()) {
        a.interface.show_setup(&a, by_user);
    } else if a.status.get() != Status::Active || by_user && !is_check() {
        a.interface.show_main(&a);
    }
}

/// Automated checks look at other windows, and one of mou would be in the way.
fn is_check() -> bool {
    // Like the test server itself, this name must not get into a release.
    #[cfg(feature = "update-test")]
    if std::env::var_os("MOU_UPDATE_URL").is_some() {
        return true;
    }
    ["MOU_REHEARSE", "MOU_SNAPSHOTS"].iter().any(|v| std::env::var_os(v).is_some())
}

/// macOS does this to a downloaded app that was never moved.
fn ui_bundle_is_temporary() -> bool {
    crate::ui::bundle().is_some_and(|b| b.components().any(|c| c.as_os_str() == "AppTranslocation"))
}

/// Chooses the language of all texts.
fn translate(l: Language) {
    text::set(match l {
        Language::Vietnamese => Lang::Vietnamese,
        Language::English => Lang::English,
        Language::System => ui::system_language(),
    });
    text::set_macos(ui::macos_language());
    ui::set_main_menu(menu::main_menu);
}

fn fail(why: &str) {
    log::line(&format!("cannot start: {why}"));
    ui::alert(t("mou cannot start"), why, &[t("Quit")], true, None);
    ui::quit();
}

fn watch_config(paths: &Paths) {
    let file = paths.config();
    let _ = std::thread::Builder::new().name("mou.watch".into()).spawn(move || {
        let Ok(mut w) = mou_sys::watch::FileWatch::new(&file) else { return };
        loop {
            if w.wait(None) {
                ui::on_main(|| act(App::reload));
            } else {
                // The folder is gone. Do not spin.
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
        }
    });
}

impl App {
    /// Uses the language of the settings, if it has changed.
    pub fn set_language(&self) {
        let language = self.config().general.language;
        // Nearly every change of the settings is about something else.
        if self.language.replace(language) == language {
            return;
        }
        let old = text::lang();
        translate(language);
        if text::lang() != old {
            self.interface.retranslate(self);
        }
    }

    // ---- status ----

    pub fn status(&self) -> Status {
        self.status.get()
    }

    /// Finds out whether mou may work now, and starts or stops everything accordingly.
    pub fn update_status(&self) {
        // The state in a picture stays as it is.
        #[cfg(debug_assertions)]
        if std::env::var_os("MOU_SNAPSHOT_STATE").is_some() && self.pretended_status.get() {
            return;
        }
        let new = if self.status.get() == Status::Broken {
            Status::Broken
        } else if !permission::is_granted() {
            self.taps_failed.set(false);
            Status::NoPermission
        } else if self.taps_failed.get() {
            Status::NeedsRestart
        } else {
            self.paused.get().unwrap_or(Status::Active)
        };
        if new == Status::NoPermission {
            self.timers.permission.set(Some(time::now() + 2 * SEC));
        }
        let old = self.status.replace(new);
        if old != new {
            log::line(&format!("status: {new:?}"));
            self.update_input();
            // Also after a start: a copy that crashed may have left the pointer changed.
            if new != Status::Active && matches!(old, Status::Active | Status::Starting) {
                self.restore_settings(false);
            }
            self.apply_settings();
            self.refresh();
            if self.launched.get() {
                self.interface.status_changed(self, old, new);
            }
        }
    }

    /// Whether nobody has decided anything yet: the settings are those of a first start, whatever its language was.
    pub fn is_new(&self) -> bool {
        let c = self.config();
        let mut first = Config::starter().rules;
        if let (Some(a), Some(b)) = (first.first_mut(), c.rules.first()) {
            a.name.clone_from(&b.name);
        }
        !self.state.borrow().content().welcomed && c.rules == first && c.profiles.is_empty()
    }

    /// The app in front, or the one before while mou itself is. Its ID and the name people know.
    pub fn app_to_adjust(&self) -> Option<(String, String)> {
        let f = self.front.borrow().clone().filter(|f| !f.bundle_id.is_empty())?;
        let name = running::list().into_iter().find(|a| a.1 == f.bundle_id).map_or(f.name, |a| a.0);
        Some((f.bundle_id, name))
    }

    /// What two apps do to the same mouse adds up: reversed twice is not reversed.
    fn look_for_other_apps(&self) {
        let new = tap::others()
            .into_iter()
            .filter_map(running::title)
            .find(|name| !self.state.borrow().content().accepted_apps.contains(name));
        if *self.other_app.borrow() != new {
            *self.other_app.borrow_mut() = new;
            self.refresh();
        }
    }

    /// Another app that changes the mouse, unless the user has accepted that.
    pub fn other_app(&self) -> Option<String> {
        self.other_app.borrow().clone()
    }

    pub fn accept_other_app(&self) {
        if let Some(name) = self.other_app() {
            let _ = self.state.borrow_mut().change(|c| c.accepted_apps.push(name));
            self.look_for_other_apps();
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused.get().is_some()
    }

    pub fn set_paused(&self, on: bool) {
        self.paused.set(on.then_some(Status::Paused));
        self.update_status();
    }

    /// Puts back everything mou has changed outside of itself. With `wait`, also what is stored in devices is back when
    /// this returns.
    fn restore_settings(&self, wait: bool) {
        let o = undo::restore_pointers(&mut self.journal.borrow_mut(), &*self.devices.borrow());
        o.remaining.into_iter().for_each(|l| self.problem(l));
        if wait {
            self.drivers.release().into_iter().for_each(|l| self.problem(l));
        } else {
            self.drivers.send(drivers::Message::Release(None));
        }
    }

    fn quit(&self) {
        self.interface.remember_window(self);
        self.save_now();
        self.events.stop();
        self.input.observers.borrow_mut().clear();
        self.restore_settings(true);
        self.drivers.send(drivers::Message::Stop);
        let _ = self.actions.send(Request::Stop);
        let _ = self.hover.send(hover::Message::Stop);
        if let Some(h) = &self.hotkeys {
            h.clear();
        }
        self.state.borrow_mut().ended();
        log::line("end");
        APP.with(|s| s.borrow_mut().take());
    }

    pub fn problem(&self, text: String) {
        log::line(&format!("problem: {text}"));
        let mut p = self.problems.borrow_mut();
        if p.back() != Some(&text) {
            p.push_back(text);
        }
        if p.len() > 20 {
            p.pop_front();
        }
    }

    pub(crate) fn news(&self, n: News) {
        match n {
            News::NoTaps => {
                self.taps_failed.set(true);
                if self.status.replace(Status::Starting) == Status::Active {
                    self.restore_settings(false);
                }
                self.update_status();
            }
            News::Broken => {
                self.problem(tf!("{} internal errors; mouse events pass unchanged now", guard::panics()));
                self.status.set(Status::Broken);
                self.update_input();
                self.restore_settings(false);
                self.refresh();
            }
            News::AutoScrollMark(p) => self.interface.mark(p),
            News::Display(d) => {
                self.display.replace(d);
                self.apply_settings();
            }
            News::WheelDetected(id, kind) => {
                let device = self.device(id).map(|d| Identity::from(&d));
                if let Some(d) = device {
                    let _ = self.state.borrow_mut().set_wheel(&d, kind);
                    self.refresh();
                }
            }
            News::Traces(list) => {
                let mut t = self.traces.borrow_mut();
                t.extend(list);
                let extra = t.len().saturating_sub(300);
                t.drain(..extra);
                drop(t);
                self.interface.show_traces(self);
            }
            News::Captured(t) => self.interface.captured(&t),
            News::NextProfile => {
                let next = {
                    let s = self.state.borrow();
                    next_profile(&self.config(), s.content().profile.as_deref())
                };
                self.set_profile(next);
            }
            News::SetProfile(p) => self.set_profile(Some(p.to_string())),
            News::Pause => self.set_paused(true),
            News::SlowPointer(device, on) => {
                self.slow.set(on.then_some(device));
                self.apply_settings();
            }
            News::Problem(text) => {
                self.problem(text);
                self.refresh();
            }
            News::Hardware(h) => {
                self.hardware.replace(h);
                self.refresh();
            }
            News::Latency(l) => self.interface.show_latency(&l),
        }
    }

    /// Shows the current state in the menu bar and in open windows.
    pub fn refresh(&self) {
        self.interface.refresh(self);
    }

    // ---- settings ----

    /// The settings in use.
    pub fn config(&self) -> Arc<Config> {
        self.unsaved.borrow().clone().unwrap_or_else(|| self.store.borrow().config().clone())
    }

    /// Changes the settings. They apply at once and are written a moment later, so that dragging a slider
    /// does not write a hundred files.
    pub fn edit(&self, change: impl FnOnce(&mut Config)) {
        if self.store.borrow().error().is_some() {
            ui::alert(
                t("The config file has a mistake"),
                t(
                    "Fix the file first, or go back to an earlier version on the History page. Until then, mou uses the last valid settings.",
                ),
                &[t("OK")],
                false,
                None,
            );
            return self.refresh();
        }
        let old = self.config();
        let mut new = (*old).clone();
        change(&mut new);
        new.rules.iter_mut().for_each(Rule::tidy);
        if new == *old {
            return;
        }
        self.unsaved.replace(Some(Arc::new(new)));
        self.timers.save.set(Some(time::now() + 400 * MS));
        self.config_changed();
        self.refresh();
    }

    pub fn save_now(&self) {
        self.flush_settings();
    }

    pub(crate) fn flush_settings(&self) -> bool {
        let Some(c) = self.unsaved.take() else { return true };
        let r = self.store.borrow_mut().save((*c).clone());
        let saved = r.is_ok();
        if let Err(e) = r {
            self.problem(e.clone());
            self.reload();
            ui::alert(t("The settings were not saved"), &e, &[t("OK")], false, None);
        }
        self.config_changed();
        self.refresh();
        saved
    }

    fn reload(&self) {
        let r = self.store.borrow_mut().reload();
        // The file wins, because somebody wrote it on purpose. But a change made here must not vanish in silence.
        let lost = matches!(r, Ok(Loaded::New | Loaded::Invalid)) && self.unsaved.borrow().is_some();
        match r {
            Ok(Loaded::Unchanged) => return,
            Ok(Loaded::New) => {
                log::line("config: reloaded");
                self.unsaved.replace(None);
            }
            Ok(Loaded::Invalid) => {
                let e = self.store.borrow().error().map(|e| (e.line, e.column));
                log::line(&format!("config: error at {e:?}, keeping the last valid settings"));
                self.unsaved.replace(None);
            }
            Err(e) => self.problem(e),
        }
        self.config_changed();
        self.refresh();
        if lost {
            let why = t("The config file has just been changed by another program. Please try again.");
            ui::alert(t("The settings were not saved"), why, &[t("OK")], false, None);
        }
    }

    /// Replaces all settings, after which the old ones are in the history.
    pub fn replace_config(&self, text: String) -> Result<(), String> {
        self.save_now();
        self.store.borrow_mut().replace(text)?;
        self.settings_replaced();
        Ok(())
    }

    /// Call after the store got other settings.
    pub fn settings_replaced(&self) {
        self.unsaved.replace(None);
        self.config_changed();
        self.refresh();
    }

    fn config_changed(&self) {
        self.schedule_update();
        self.events.send(Message::Config(self.config()));
        self.observe_other_mice();
        self.update_profile();
        self.set_shortcuts();
        self.apply_settings();
        // Later, because the control that made this change may be in a window that is replaced.
        ui::on_main(|| act(Self::set_language));
    }

    // ---- profiles ----

    pub fn profile(&self) -> Option<Arc<str>> {
        self.profile.borrow().clone()
    }

    /// Chooses a profile by hand; `None` goes back to automatic.
    pub fn set_profile(&self, name: Option<String>) {
        let known = |n: &String| self.config().profiles.iter().any(|p| p.name == *n);
        let name = match name {
            Some(n) if !known(&n) => {
                self.problem(tf!("There is no profile “{}”.", n));
                return self.refresh();
            }
            n => n,
        };
        let _ = self.state.borrow_mut().change(|s| s.profile = name);
        self.update_profile();
        self.apply_settings();
        self.refresh();
    }

    fn update_profile(&self) {
        let new = {
            let state = self.state.borrow();
            active_profile(&self.config(), state.content().profile.as_deref(), self.front.borrow().as_ref())
        };
        if self.profile.replace(new.clone()) != new {
            log::line("profile changed");
        }
        self.events.send(Message::Profile(new));
    }

    fn front_app_changed(&self) {
        let front = running::frontmost().map(|(_, a)| a);
        // While settings are edited, the app before stays the interesting one.
        if front.as_ref().is_some_and(|f| f.bundle_id == crate::BUNDLE_ID) {
            return;
        }
        if self.front.replace(front.clone()) == front {
            return;
        }
        let before = self.profile();
        self.update_profile();
        self.apply_settings();
        if before != self.profile() {
            self.refresh();
        }
    }

    pub fn front_app(&self) -> Option<AppInfo> {
        self.front.borrow().clone()
    }

    // ---- keyboard and displays ----

    fn read_key_repeat(&self) {
        let now = prefs::key_repeat();
        if self.repeat.replace(now) != now {
            self.events.send(Message::Repeat(now.0, now.1));
        }
    }

    fn set_keyboard(&self) {
        let map = KeyMap::current(self.mtm);
        self.events.send(Message::Keys(map.clone()));
        let _ = self.actions.send(Request::Keys(map));
        // The same keys have other codes now.
        self.shortcuts.take();
        self.set_shortcuts();
    }

    fn set_shortcuts(&self) {
        let c = self.config();
        let mut keys = vec![(PANIC_SHORTCUT, c.general.panic_shortcut.clone())];
        keys.extend(
            c.profiles.iter().enumerate().filter_map(|(i, p)| Some((i as u32 + 1, p.shortcut.clone()?))),
        );
        // One that failed may be free by now.
        if *self.shortcuts.borrow() == keys && self.failed_shortcuts.borrow().is_empty() {
            return;
        }
        if let Some(h) = &self.hotkeys {
            let failed = h.set(&keys, &KeyMap::current(self.mtm));
            self.failed_shortcuts.replace(failed);
            self.shortcuts.replace(keys);
        }
    }

    fn shortcut(&self, id: u32) {
        if id == PANIC_SHORTCUT {
            log::line("panic shortcut");
            return self.set_paused(!self.is_paused());
        }
        let name = self.config().profiles.get(id as usize - 1).map(|p| p.name.clone());
        // Pressing it again goes back to automatic.
        let current = self.state.borrow().content().profile.clone();
        self.set_profile(name.filter(|n| Some(n) != current.as_ref()));
    }

    fn set_displays(&self) {
        let list = display::list(self.mtm);
        self.displays.replace(list.clone());
        let _ = self.actions.send(Request::Displays(list.clone()));
        self.events.send(Message::Displays(list, display::link_seeds(self.mtm)));
    }

    pub fn displays(&self) -> Vec<Display> {
        self.displays.borrow().clone()
    }

    // ---- pictures ----

    /// Puts the app into a state that is hard to reach, for pictures of the interface.
    #[cfg(debug_assertions)]
    pub(crate) fn pretend(&self, state: &str) {
        use mou_core::hidpp::{Charging, DpiValues};
        use mou_core::types::Button;
        let device = |n: u64, kind, name: &str| Mouse {
            id: DeviceId(n),
            info: DeviceInfo {
                kind,
                vendor: 0x1209,
                product: 0x0100 + n as u32,
                name: name.into(),
                serial: (n == 1).then(|| "A1B2C3D4".into()),
                location: Some(n),
                transport: if n == 1 { "Bluetooth" } else { "USB" }.into(),
                buttons: Some(5),
            },
            battery: (n == 1).then_some(Battery { percent: 80, charging: Charging::Discharging }),
        };
        let trackpad = device(3, DeviceKind::Trackpad, "Trackpad");
        let hardware = |problem: Option<&str>| Hardware {
            driver: "HID++ 2.0",
            devices: vec![DeviceId(1)],
            name: None,
            battery: None,
            dpi: problem.is_none().then_some((DpiValues::Steps { range: 200..=8000, step: 50 }, 1000)),
            high_resolution: problem.is_none().then_some(true),
            buttons: vec![(Button(200), "Gesture button".into()), (Button(201), "Wheel mode button".into())],
            problem: problem.map(String::from),
        };
        let status = |s| {
            self.pretended_status.set(true);
            self.status.set(s);
        };
        match state {
            "active" => status(Status::Active),
            "paused" => status(Status::Paused),
            "crashed" => status(Status::PausedAfterCrashes),
            "permission" => status(Status::NoPermission),
            "restart" => status(Status::NeedsRestart),
            "internal" => status(Status::Broken),
            "other" => {
                status(Status::Active);
                self.other_app.replace(Some("Other Mouse App".into()));
            }
            "events" => {
                let event = |i: u64, input: &str, output: &str| Trace {
                    t: i * 40 * MS,
                    device: Some(DeviceId(1)),
                    input: input.into(),
                    rules: vec![0],
                    output: output.into(),
                };
                let mut all: Vec<Trace> = (0..24)
                    .map(|i| {
                        let input = format!("{} {} +{i} notches", t("trace|wheel"), t("trace|vertical"));
                        event(i, &input, t("follows the smooth curve"))
                    })
                    .collect();
                for (i, b) in [Button::BACK, Button::MIDDLE].into_iter().enumerate() {
                    let i = 30 + 2 * i as u64;
                    all.push(event(i, &tf!("{} down", b), t("waiting: may become a gesture")));
                    all.push(event(i + 1, &tf!("{} up", b), &tf!("action: {}", "Mission Control")));
                }
                self.traces.replace(all.into());
            }
            "nothing" => drop(self.pretended.replace(Some(vec![]))),
            "trackpad" => drop(self.pretended.replace(Some(vec![trackpad]))),
            "mice" | "silent" => {
                let long = "A Wireless Mouse with a Remarkably Long Name for Work and Travel";
                let all = vec![
                    device(1, DeviceKind::Mouse, "Office Mouse"),
                    device(2, DeviceKind::Mouse, long),
                    trackpad,
                ];
                self.pretended.replace(Some(all));
                let silent = (state == "silent").then_some("The device did not answer.");
                self.hardware.replace(vec![hardware(silent)]);
            }
            other => self.pretend_phase(other),
        }
    }

    // ---- devices ----

    fn device(&self, id: DeviceId) -> Option<DeviceInfo> {
        self.devices.borrow().list().find(|d| d.0 == id).map(|d| d.1.clone())
    }

    /// Every connected device once, even if it has several interfaces.
    pub fn mice(&self) -> Vec<Mouse> {
        #[cfg(debug_assertions)]
        if let Some(m) = &*self.pretended.borrow() {
            return m.clone();
        }
        let mut out: Vec<Mouse> = Vec::new();
        for (id, info) in self.devices.borrow().list() {
            if out.iter().any(|m| m.info == *info) {
                continue;
            }
            let battery = self.hardware_of(id).and_then(|h| h.battery);
            let battery = battery.or_else(|| self.batteries.borrow().get(&id).copied());
            out.push(Mouse { id, info: info.clone(), battery });
        }
        out.sort_by_key(|m| (m.info.kind == DeviceKind::Trackpad, m.info.name.clone(), m.info.location));
        out
    }

    pub fn hardware_of(&self, id: DeviceId) -> Option<Hardware> {
        self.hardware.borrow().iter().find(|h| h.devices.contains(&id)).cloned()
    }

    fn update_input(&self) {
        let active = self.input.enabled(self.status.get());
        // Ask the tap to stop before closing devices. On startup, give it the observers first.
        if !active {
            self.events.send(Message::Active(false));
        }
        self.observe_mice(active);
        if active {
            self.events.send(Message::Active(true));
        }
    }

    fn observe_mice(&self, active: bool) {
        let mut watchers = self.input.observers.borrow_mut();
        watchers.clear();
        let mut inputs = mouse::Inputs::default();
        if active {
            let devices = self.devices.borrow();
            let mice = || devices.list().filter(|(_, i)| i.kind == DeviceKind::Mouse);
            // Movement wakes this thread for every report of a mouse, so only if a rule needs to know which one moved.
            let motion =
                self.config().tells_apart(mice().map(|(_, i)| i).collect::<Vec<_>>().iter().copied());
            self.input.motion.set(motion);
            for (id, info) in mice() {
                if let Some(watcher) = inputs.watch(id, info, motion) {
                    watchers.push(watcher);
                }
            }
        }
        self.events.send(Message::Inputs(inputs));
    }

    /// A changed rule can make it matter which mouse moved, or no longer.
    fn observe_other_mice(&self) {
        let devices = self.devices.borrow();
        let mice: Vec<_> = devices.list().map(|(_, i)| i).filter(|i| i.kind == DeviceKind::Mouse).collect();
        let active = self.input.enabled(self.status.get());
        if active && self.config().tells_apart(mice.iter().copied()) != self.input.motion.get() {
            self.observe_mice(true);
        }
    }

    fn rescan(&self) {
        let new = Devices::scan();
        if !new.is_connected() {
            return;
        }
        let ids = |d: &Devices| d.list().map(|x| x.0).collect::<Vec<_>>();
        let (before, after) = (ids(&self.devices.borrow()), ids(&new));
        for id in before.iter().filter(|i| !after.contains(i)) {
            log::line("device disconnected");
            self.events.send(Message::Removed(*id));
            self.batteries.borrow_mut().remove(id);
        }
        for (id, info) in new.list().filter(|(i, _)| !before.contains(i)) {
            log::line("device connected");
            self.events.send(Message::Added(id, info.clone()));
        }
        self.devices.replace(new);
        self.observe_mice(self.input.enabled(self.status.get()));
        self.apply_settings();
        self.read_batteries();
        self.refresh();
    }

    fn context(&self) -> Context {
        Context {
            profile: self.profile(),
            app: self.front.borrow().clone().map(Arc::new),
            display: self.display.borrow().clone(),
        }
    }

    /// The settings of a device now, for the app in front.
    pub fn resolved(&self, info: &DeviceInfo) -> Resolved {
        resolve(&self.config(), Some(info), &self.context())
    }

    /// Brings pointer and hardware settings of all devices in line with the rules.
    fn apply_settings(&self) {
        let active = self.status.get() == Status::Active;
        if !active {
            return;
        }
        let mut hardware = Vec::new();
        let mut problems = Vec::new();
        {
            let devices = self.devices.borrow();
            let mut journal = self.journal.borrow_mut();
            for (id, info) in devices.list() {
                let r = self.resolved(info);
                let mut values = pointer_values(&r);
                let slow = info.kind == DeviceKind::Mouse
                    && self.slow.get().is_some_and(|d| d.is_none_or(|d| d == id));
                if slow {
                    let original = |p| undo::original_pointer(&journal, &*devices, id.0, p);
                    slow_down(&mut values, r.pointer.slow_factor, original);
                }
                if let Err(e) = undo::apply_pointer(&mut journal, &*devices, id.0, &values) {
                    problems.push(e);
                }
                if info.kind == DeviceKind::Mouse {
                    hardware.push((id, info.clone(), wanted(&r)));
                }
            }
        }
        problems.into_iter().for_each(|p| self.problem(p));
        self.drivers.send(drivers::Message::Devices(hardware));
    }

    /// Whether macOS lets mou change pointer settings.
    pub fn can_change_pointer(&self) -> bool {
        self.devices.borrow().can_change_pointer()
    }

    fn read_batteries(&self) {
        let mut ask_bluetooth = false;
        for m in self.mice().iter().filter(|m| m.info.kind == DeviceKind::Mouse) {
            let known = battery::from_system(&m.info);
            if let Some(percent) = known {
                self.set_battery(m.id, percent);
            } else if m.info.transport == "Bluetooth Low Energy" && self.hardware_of(m.id).is_none() {
                ask_bluetooth = true;
            }
        }
        // macOS asks the user before an app may use Bluetooth, so only do it if it can help.
        if ask_bluetooth {
            let mut b = self.bluetooth.borrow_mut();
            match &*b {
                Some(b) => b.refresh(),
                None => {
                    *b = Some(BluetoothBattery::new(self.mtm, |name, percent| {
                        with(|a| {
                            for m in a.mice().iter().filter(|m| m.info.name == name) {
                                a.set_battery(m.id, percent);
                            }
                            a.refresh();
                        });
                    }));
                }
            }
        }
        self.timers.battery.set(Some(time::now() + BATTERY_INTERVAL));
    }

    fn set_battery(&self, id: DeviceId, percent: u8) {
        use mou_core::hidpp::Charging;
        let b = Battery { percent, charging: Charging::Discharging };
        self.batteries.borrow_mut().insert(id, b);
    }

    /// The rule for exactly this device. Creates it if there is none, and returns `None` if the settings cannot be changed.
    pub fn rule_for(&self, info: &DeviceInfo) -> Option<usize> {
        let when = When { device: DeviceMatch::exactly(info), ..Default::default() };
        if let Some(i) = self.config().rules.iter().position(|r| r.when == when) {
            return Some(i);
        }
        self.edit(|c| {
            c.rules.push(Rule { name: info.name.clone(), when: when.clone(), ..Default::default() });
        });
        self.config().rules.iter().position(|r| r.when == when)
    }
}

/// macOS stores these numbers multiplied by 65536.
const ONE: f64 = 65536.0;

/// Translates pointer settings into the properties of macOS.
fn pointer_values(r: &Resolved) -> Vec<(Property, Option<i64>)> {
    let fixed = |v: f64| (v * ONE).round() as i64;
    vec![
        (Property::Resolution, r.pointer.speed.map(|s| fixed(resolution(s)))),
        (Property::Linear, r.pointer.linear.map(i64::from)),
        (Property::Acceleration, r.pointer.acceleration.map(fixed)),
    ]
}

/// Makes the pointer slower. A higher resolution means more counts for the same way. Without acceleration, macOS does
/// not look at the resolution and only multiplies by the number for the acceleration.
fn slow_down(
    values: &mut [(Property, Option<i64>)],
    factor: f64,
    original: impl Fn(Property) -> Option<i64>,
) {
    let now = |values: &[(Property, Option<i64>)], p| {
        values.iter().find(|v| v.0 == p).and_then(|v| v.1).or_else(|| original(p))
    };
    let (what, factor) = if now(values, Property::Linear) == Some(1) {
        (Property::Acceleration, factor)
    } else {
        (Property::Resolution, 1.0 / factor)
    };
    let slower = now(values, what).map(|n| ((n as f64 * factor).round() as i64).max(1));
    if let Some(v) = values.iter_mut().find(|v| v.0 == what) {
        v.1 = slower;
    }
}

/// The pointer moves by 1/resolution per count, so equal steps of the speed have to be equal steps of that.
fn resolution(speed: f64) -> f64 {
    const SLOW: f64 = 1.0 / 1200.0;
    const FAST: f64 = 1.0 / 40.0;
    1.0 / (SLOW + speed.clamp(0.0, 1.0) * (FAST - SLOW))
}

/// The speed setting that matches a property of macOS.
pub fn speed_of(resolution_property: i64) -> f64 {
    const SLOW: f64 = 1.0 / 1200.0;
    const FAST: f64 = 1.0 / 40.0;
    let per_count = ONE / (resolution_property.max(1) as f64);
    ((per_count - SLOW) / (FAST - SLOW)).clamp(0.0, 1.0)
}

/// Speed of a mouse that nobody has changed (400 counts per inch).
pub const NORMAL_SPEED: f64 = 0.069;

fn wanted(r: &Resolved) -> Wanted {
    let mut controls: std::collections::BTreeSet<u16> = std::collections::BTreeSet::new();
    let auto = r.auto_scroll.iter().map(|a| &a.trigger);
    let moving = match &r.move_scroll {
        mou_core::config::MoveScroll::Hold(t) => Some(t),
        _ => None,
    };
    for t in r.mappings.iter().map(|m| &m.trigger).chain(auto).chain(moving) {
        controls.extend(t.buttons().iter().chain(&t.hold).filter_map(|b| b.control()));
    }
    Wanted { dpi: r.hardware.dpi, high_resolution: r.hardware.high_resolution_wheel, controls }
}

/// The current pointer values of a device, for the interface.
impl App {
    pub fn pointer_now(&self, id: DeviceId) -> [Option<i64>; 3] {
        Property::ALL.map(|p| self.devices.borrow().get(id, p))
    }
}

impl App {
    /// Speed and acceleration of the pointer as they are now, in the numbers of the settings.
    pub fn pointer_of_mouse(&self) -> (Option<f64>, Option<f64>) {
        let Some(m) = self.mice().into_iter().find(|m| m.info.kind == DeviceKind::Mouse) else {
            return (None, None);
        };
        let [resolution, _, acceleration] = self.pointer_now(m.id);
        (resolution.map(speed_of), acceleration.map(|v| v as f64 / ONE))
    }
}

/// Text for a value that may be left to macOS.
pub fn or_system(v: Option<OrSystem>) -> Option<f64> {
    v.and_then(OrSystem::value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rescan_or_permission_change_cannot_restart_input_in_an_inactive_session() {
        let session = InputSession::default();
        assert!(session.enabled(Status::Active));
        session.inactive.set(true);
        assert!(!session.enabled(Status::Active));
        assert!(!session.enabled(Status::NoPermission));
        assert!(!session.enabled(Status::Active));
        session.inactive.set(false);
        assert!(!session.enabled(Status::Paused));
        assert!(!session.enabled(Status::Broken));
        assert!(session.enabled(Status::Active));
    }

    #[test]
    fn speed_and_resolution_match() {
        assert!((resolution(0.0) - 1200.0).abs() < 1e-6 && (resolution(1.0) - 40.0).abs() < 1e-6);
        for s in [0.0, 0.05, NORMAL_SPEED, 0.5, 1.0] {
            assert!((speed_of((resolution(s) * ONE) as i64) - s).abs() < 1e-3, "{s}");
        }
        assert!((resolution(NORMAL_SPEED) - 400.0).abs() < 2.0);
        assert!((speed_of(26_214_400) - NORMAL_SPEED).abs() < 1e-3);
    }

    #[test]
    fn only_mapped_special_buttons_are_taken_from_the_device() {
        let text = "version = 1\n[[rule]]\nbuttons.map = [{ trigger = \"control-0x00c3\", click = \"mission-control\" }, { trigger = \"back\", click = \"nothing\" }]\nhardware.dpi = 1200\n";
        let c = mou_core::config::parse(text).unwrap();
        let w = wanted(&resolve(&c, None, &Context::default()));
        assert_eq!((w.dpi, w.controls.into_iter().collect::<Vec<_>>()), (Some(1200), vec![0xc3]));
    }

    #[test]
    fn the_pointer_gets_slower_with_and_without_acceleration() {
        let all = |r, l, a| [(Property::Resolution, r), (Property::Linear, l), (Property::Acceleration, a)];
        let system = |linear| {
            move |p| match p {
                Property::Resolution => Some(400),
                Property::Linear => Some(linear),
                Property::Acceleration => Some(1000),
            }
        };
        for (before, linear, after) in [
            (all(None, None, None), 0, all(Some(800), None, None)),
            (all(Some(200), Some(0), Some(500)), 1, all(Some(400), Some(0), Some(500))),
            (all(Some(200), Some(1), Some(500)), 0, all(Some(200), Some(1), Some(250))),
            (all(None, None, None), 1, all(None, None, Some(500))),
        ] {
            let mut v = before;
            slow_down(&mut v, 0.5, system(linear));
            assert_eq!(v, after);
        }
    }
}
