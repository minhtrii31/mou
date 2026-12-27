//! Everything a mapping can start that may take a while: shell commands, media keys, windows, spaces.

use super::events::{self, Events};
use super::{News, Tell};
use mou_core::action::{Action, Command};
use mou_core::text::{mac, t};
use mou_core::tf;
use mou_core::types::{MS, Ns, Point, Rect};
use mou_store::log;
use mou_sys::display::Display;
use mou_sys::keymap::KeyMap;
use mou_sys::post::{self, MediaKey, Poster};
use mou_sys::spaces::{self, DockAction, SystemShortcut};
use mou_sys::{ax, guard, time};
use std::collections::HashMap;
use std::process::{Child, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

pub enum Request {
    Run(Action, Point),
    /// Whether a click at this point would do something.
    IsPressable(u32, Point),
    /// Puts the pointer back. This takes 0.5 ms and sometimes 5, too long for every movement of a fast
    /// mouse, so it does not happen on the event thread. See [`Hold`].
    Warp(Point, Arc<Hold>),
    Keys(KeyMap),
    Displays(Vec<Display>),
    Events(Events),
    Stop,
}

/// Joins several wishes to put the pointer back into one.
#[derive(Default)]
pub struct Hold(AtomicU64);

/// A pointer that jumps back this late would only confuse.
const TOO_LATE: Ns = 100 * MS;

impl Hold {
    /// Returns whether a request has to be sent, because none is waiting.
    pub fn ask(&self, now: Ns) -> bool {
        self.0.swap(now.max(1), Ordering::AcqRel) == 0
    }

    /// Returns whether the pointer still has to go back. Whoever asks after this needs a new request.
    fn take(&self, now: Ns) -> bool {
        now.saturating_sub(self.0.swap(0, Ordering::AcqRel)) < TOO_LATE
    }
}

pub fn start(tell: Tell) -> Sender<Request> {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("mou.actions".into())
        .spawn(move || {
            let mut r = Runner {
                tell,
                poster: Poster::new(),
                displays: vec![],
                events: None,
                children: vec![],
                sizes: HashMap::new(),
            };
            r.run(&rx);
        })
        .expect("the action thread can start");
    tx
}

struct Runner {
    tell: Tell,
    poster: Poster,
    displays: Vec<Display>,
    events: Option<Events>,
    /// Commands that have not ended yet. They are collected so that no zombies stay behind.
    children: Vec<Child>,
    /// Sizes of windows before they were maximized.
    sizes: HashMap<u32, Rect>,
}

impl Runner {
    fn run(&mut self, rx: &Receiver<Request>) {
        loop {
            let r = if self.children.is_empty() {
                rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                rx.recv_timeout(Duration::from_secs(1))
            };
            self.children.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
            match r {
                Ok(Request::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
                Ok(r) => guard::guard((), || self.handle(r)),
            }
        }
    }

    fn handle(&mut self, r: Request) {
        match r {
            Request::Run(a, at) => {
                log::line(&format!("action: {}", a.category()));
                if let Err(why) = self.perform(&a, at) {
                    (self.tell)(News::Problem(format!("{}: {why}", a.title())));
                }
            }
            Request::IsPressable(id, at) => {
                let yes = ax::is_pressable(at);
                if let Some(e) = &self.events {
                    e.send(events::Message::Pressable(id, yes));
                }
            }
            Request::Warp(p, hold) => {
                if hold.take(time::now()) {
                    post::warp(p);
                }
            }
            Request::Keys(k) => self.poster.set_keymap(k),
            Request::Displays(d) => self.displays = d,
            Request::Events(e) => self.events = Some(e),
            Request::Stop => {}
        }
    }

    fn perform(&mut self, a: &Action, at: Point) -> Result<(), String> {
        use Command as C;
        let dock = |d| {
            let no = t("this version of macOS does not offer it to other apps");
            if spaces::dock(d) { Ok(()) } else { Err(no.to_string()) }
        };
        let press = |s| {
            let off = tf!(
                "it is switched off in System Settings: {} > {}",
                mac("Keyboard"),
                mac("Keyboard Shortcuts")
            );
            if spaces::press(&self.poster, s) { Ok(()) } else { Err(off.to_string()) }
        };
        let window =
            |ok| if ok { Ok(()) } else { Err(t("the window under the pointer does not allow it").into()) };
        let media = |k| {
            self.poster.media(k);
            Ok(())
        };
        let command = match a {
            Action::Command(c) => *c,
            Action::Run(text) => return self.shell(text),
            Action::Open(what) => return self.open(what),
            Action::Profile(p) => {
                (self.tell)(News::SetProfile(p.clone()));
                return Ok(());
            }
            // The engine does all others itself.
            _ => return Ok(()),
        };
        match command {
            C::MissionControl => dock(DockAction::MissionControl),
            C::AppExpose => dock(DockAction::AppExpose),
            C::ShowDesktop => dock(DockAction::ShowDesktop),
            C::Launchpad => dock(DockAction::Launchpad),
            C::SpaceLeft => press(SystemShortcut::SpaceLeft),
            C::SpaceRight => press(SystemShortcut::SpaceRight),
            C::LookUp => press(SystemShortcut::LookUp),
            C::NextWindow => press(SystemShortcut::NextWindow),
            C::ScreenshotScreen => press(SystemShortcut::ScreenshotScreen),
            C::ScreenshotArea => press(SystemShortcut::ScreenshotArea),
            C::ScreenshotTools => press(SystemShortcut::ScreenshotTools),
            C::Spotlight => press(SystemShortcut::Spotlight),
            C::NotificationCenter => press(SystemShortcut::NotificationCenter),
            C::Maximize => {
                let area = self.displays.iter().find(|d| d.frame.contains(at)).map(|d| d.usable);
                window(area.is_some_and(|a| ax::maximize_at(at, a, &mut self.sizes)))
            }
            C::Minimize => window(ax::minimize_at(at)),
            C::SmartZoom => {
                self.poster.smart_zoom();
                Ok(())
            }
            C::VolumeUp => media(MediaKey::VolumeUp),
            C::VolumeDown => media(MediaKey::VolumeDown),
            C::Mute => media(MediaKey::Mute),
            C::PlayPause => media(MediaKey::Play),
            C::NextTrack => media(MediaKey::Next),
            C::PreviousTrack => media(MediaKey::Previous),
            C::BrightnessUp => media(MediaKey::BrightnessUp),
            C::BrightnessDown => media(MediaKey::BrightnessDown),
            C::KeyboardBrightnessUp => media(MediaKey::KeyboardBrightnessUp),
            C::KeyboardBrightnessDown => media(MediaKey::KeyboardBrightnessDown),
            C::NextProfile => {
                (self.tell)(News::NextProfile);
                Ok(())
            }
            C::PauseMou => {
                (self.tell)(News::Pause);
                Ok(())
            }
            // Keys and everything that has to do with the mouse itself: the engine does it. All of them are named, so that
            // a new command cannot be forgotten here.
            C::NextApp
            | C::PreviousApp
            | C::FullScreen
            | C::HideApp
            | C::ZoomIn
            | C::ZoomOut
            | C::PinchIn
            | C::PinchOut
            | C::RotateLeft
            | C::RotateRight
            | C::GoBack
            | C::GoForward
            | C::NextTab
            | C::PreviousTab
            | C::NewTab
            | C::CloseTab
            | C::ReopenTab
            | C::Reload
            | C::PageTop
            | C::PageEnd
            | C::Copy
            | C::Paste
            | C::PastePlain
            | C::Cut
            | C::Undo
            | C::Redo
            | C::SelectAll
            | C::Find
            | C::Save
            | C::Emoji
            | C::LockScreen
            | C::DragLock
            | C::SlowPointer => Ok(()),
        }
    }

    /// Opens an app, file, folder, or address, as a double click in the Finder would.
    fn open(&mut self, what: &str) -> Result<(), String> {
        let path = match (what.strip_prefix("~/"), mou_store::home()) {
            (Some(rest), Some(home)) => home.join(rest),
            _ => what.into(),
        };
        if !what.contains("://") && !path.exists() {
            return Err(tf!(
                "{} is not there anymore",
                path.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
        let mut c = std::process::Command::new("/usr/bin/open");
        c.arg(path).env_remove("MOU_HOME").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        self.children.push(c.spawn().map_err(|e| e.to_string())?);
        Ok(())
    }

    /// A login shell, so that programs are found as in Terminal.
    fn shell(&mut self, text: &str) -> Result<(), String> {
        use std::os::unix::process::CommandExt;
        let mut c = std::process::Command::new("/bin/zsh");
        c.args(["-lc", text])
            .env_remove("MOU_HOME")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            // The command goes on when mou quits.
            .process_group(0);
        if let Some(home) = mou_store::home() {
            c.current_dir(home);
        }
        // The error does not contain the command.
        let child = c.spawn().map_err(|e| tf!("the shell could not start: {}", e))?;
        self.children.push(child);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_goes_back_once_and_never_late() {
        let hold = Hold::default();
        assert!(hold.ask(1000 * MS));
        assert!(!hold.ask(1050 * MS), "the first request is still waiting");
        assert!(hold.take(1140 * MS), "the last wish counts");
        assert!(hold.ask(1150 * MS));
        assert!(!hold.take(2000 * MS), "too late");
        assert!(hold.ask(2001 * MS));
    }
    use std::sync::{Arc, Mutex};

    #[test]
    fn shell_commands_run_without_blocking_and_are_collected() {
        let file = std::env::temp_dir().join(format!("mou-shell-{}", std::process::id()));
        let tx = start(Arc::new(|_| {}));
        let start_time = std::time::Instant::now();
        let slow = format!("run sleep 0.3; echo done > '{}'", file.display());
        tx.send(Request::Run(slow.parse().unwrap(), Point::default())).unwrap();
        assert!(start_time.elapsed() < Duration::from_millis(100));
        while !file.exists() && start_time.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::fs::remove_file(&file).unwrap();
        tx.send(Request::Stop).unwrap();
    }

    #[test]
    fn a_missing_file_is_reported() {
        let mut r = Runner {
            tell: Arc::new(|_| {}),
            poster: Poster::new(),
            displays: vec![],
            events: None,
            children: vec![],
            sizes: HashMap::new(),
        };
        let e = r.perform(&"open /no/such/App.app".parse().unwrap(), Point::default()).unwrap_err();
        assert!(e.starts_with("App.app"), "{e}");
    }

    #[test]
    fn profile_actions_go_to_the_main_thread() {
        let got = Arc::new(Mutex::new(vec![]));
        let g = got.clone();
        let tx = start(Arc::new(move |n| g.lock().unwrap().push(format!("{n:?}"))));
        for a in ["profile Work", "next-profile", "pause-mou"] {
            tx.send(Request::Run(a.parse().unwrap(), Point::default())).unwrap();
        }
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while got.lock().unwrap().len() < 3 && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(*got.lock().unwrap(), ["SetProfile(\"Work\")", "NextProfile", "Pause"]);
        tx.send(Request::Stop).unwrap();
    }
}
