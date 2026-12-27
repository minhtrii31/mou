//! The window for the first start: first the permission, then the few settings most people want. It is the only
//! window until that is done, and goes away by itself.

use super::prefs::{language_index, language_popup, set_login};
use crate::app::{App, Status, act, with};
use mou_core::config::{BackForward, Rule, Smoothing};
use mou_core::text::{mac, t};
use mou_core::tf;
use mou_sys::login::{self, LoginItem};
use mou_sys::ui::{
    self, Align, Button, Label, Popup, Style, Switch, View, Window, app_icon, centered, mark, padded, row,
    sections, spacer,
};
use mou_sys::{app as programs, permission, prefs};
use std::cell::Cell;

const WIDTH: f64 = 460.0;
const SYSTEM_SETTINGS: &str = "com.apple.systempreferences";

/// Tells the new copy that it comes from [`restart`] because of the permission, so that this happens only once.
pub const AGAIN: &str = "--again";
/// Nobody was looking at a window, so none opens.
const QUIETLY: &str = "--quietly";

/// Whether the user has opened mou, and not macOS or mou itself.
pub fn is_by_user() -> bool {
    let quiet = |a: String| a == QUIETLY || a == crate::update::RELAUNCH;
    !ui::opened_at_login() && !std::env::args().any(quiet)
}

pub struct Setup {
    window: Window,
    title: Label,
    text: Label,
    /// How to give the permission.
    steps: View,
    /// What helps if macOS and mou do not agree. Only of interest after a first try.
    trouble: View,
    /// The first settings, once everything works.
    start: View,
    language: Popup,
    /// Reverse, smooth, and back and forward.
    quick: [Switch; 3],
    login: Switch,
    login_row: View,
    more: Button,
    main: Button,
    /// Whether the first settings are on screen. They stay until the user is done with them.
    started: Cell<bool>,
    /// Whether the main window comes next, because the user wanted to see it.
    pub(super) to_main: Cell<bool>,
    /// Whether mou opened System Settings, and may close it again.
    opened: Cell<bool>,
}

/// What to do in System Settings. The names there changed with macOS 27.3.
fn steps() -> Vec<View> {
    let old = is_old();
    let pane =
        if old { mac("Device Control and Data Access") } else { mac("System & App Protection Override") };
    let missing = tf!("If it is missing there: click +, choose mou, and click {}.", mac("Open"));
    let open = (t("Open System Settings").to_string(), format!("{} › {pane}", mac("Privacy & Security")));
    let rest = if old {
        [
            (t("Add mou to the list").to_string(), missing),
            (t("Switch mou on").into(), t("Confirm with Touch ID or your password.").into()),
        ]
    } else {
        let apps = tf!("“{}” is not enough.", mac("Choose Apps"));
        let first =
            tf!("Up to “{}”, then Touch ID or your password.", mac("Allow System & App Protection Override"));
        let on = tf!("“{}” has to be on for mou.", mac("Control Your Entire Mac and All Apps"));
        [
            (tf!("Add mou and choose “{}”", mac("Override System Protections")), format!("{missing} {apps}")),
            (t("Confirm what macOS asks").into(), format!("{first} {on}")),
        ]
    };
    let numbers = ["1.circle", "2.circle", "3.circle"];
    let all = std::iter::once(open).chain(rest);
    numbers.into_iter().zip(all).map(|(n, (title, note))| point(n, &title, &note, None)).collect()
}

fn is_old() -> bool {
    prefs::macos_version() < (27, 3)
}

/// A symbol, what it is about, and perhaps a control.
fn point(symbol: &str, title: &str, note: &str, control: Option<View>) -> View {
    let texts =
        sections(2.0, vec![Label::new(title, Style::Heading).into(), Label::new(note, Style::Note).into()]);
    let mut parts = vec![mark(symbol, 20.0).width(28.0), texts];
    parts.extend(control);
    row(12.0, Align::Center, parts)
}

/// Whether mou cannot work before something is done in this window.
pub fn is_missing(s: Status) -> bool {
    matches!(s, Status::NoPermission | Status::NeedsRestart)
}

impl Setup {
    pub fn new() -> Self {
        let finder = Button::new(t("Show mou in Finder"), || {
            if let Some(p) = bundle() {
                ui::reveal(&p);
            }
        });
        let trouble = sections(
            10.0,
            vec![
                point(
                    "questionmark.circle",
                    t("Switched on, but nothing happens?"),
                    t("Choose mou in the list, click −, and add it again. Then restart mou."),
                    None,
                ),
                row(
                    8.0,
                    Align::Center,
                    vec![spacer(), finder.view(), Button::new(t("Restart mou"), restart).into()],
                ),
            ],
        );
        trouble.set_hidden(true);
        let promise =
            Label::new(t("mou never watches the keyboard, and only goes online for updates."), Style::Note);
        let mut list = steps();
        list.extend([trouble.clone(), promise.view()]);
        let steps = sections(16.0, list);

        let reverse = quick(t("Reverse the wheel"), |r, on| {
            for axis in [&mut r.scroll.vertical, &mut r.scroll.horizontal] {
                axis.get_or_insert_default().reverse = on.then_some(true);
            }
        });
        let smooth = quick(t("Smooth scrolling"), |r, on| {
            for axis in [&mut r.scroll.vertical, &mut r.scroll.horizontal] {
                axis.get_or_insert_default().smooth = on.then_some(Smoothing::EaseInOut);
            }
        });
        let back = quick(t("Back and forward in every app"), |r, on| {
            r.buttons.back_forward = on.then_some(BackForward::Both);
        });
        let login = Switch::new(t("Open at login"), set_login);
        let login_row = point(
            "power",
            t("Open at login"),
            t("Without mou, your mouse is as it was before."),
            Some(login.view()),
        );
        let start = sections(
            16.0,
            vec![
                point(
                    "arrow.up.arrow.down",
                    t("Reverse the wheel"),
                    t("The trackpad keeps its own direction."),
                    Some(reverse.view()),
                ),
                point(
                    "scroll",
                    t("Smooth scrolling"),
                    t("The page glides instead of jumping."),
                    Some(smooth.view()),
                ),
                point(
                    "arrow.left.arrow.right",
                    t("Back and forward in every app"),
                    t("For the two buttons at the side of the mouse."),
                    Some(back.view()),
                ),
                login_row.clone(),
                Label::new(
                    t("From now on, you find mou in the menu bar. ⌃⌥⌘P stops everything at once if something feels wrong."),
                    Style::Note,
                )
                .into(),
            ],
        );

        let title = Label::new("", Style::Title).centered();
        let text = Label::new("", Style::Body).subdued().centered().wrap(380.0);
        let language = language_popup();
        let more = Button::new(t("More Settings…"), || {
            act(|a| {
                a.interface.close_setup();
                a.interface.show_window(a, None);
            });
        });
        let main = Button::new("", || act(go_on)).default();
        let footer = row(
            8.0,
            Align::Center,
            vec![language.view().tip(t("Language")), spacer(), more.view(), main.view()],
        );
        let head = centered(8.0, vec![app_icon(64.0), title.view(), text.view()]);
        let content = sections(22.0, vec![head, steps.clone(), start.clone(), footer]);
        let window = Window::new(t("Set Up mou"), (WIDTH, 480.0), false);
        window.hide_title();
        // The buttons of the window lie above the icon.
        window.set_content(&padded(content, 28.0, 26.0).width(WIDTH));
        window.on_close(|| act(|a| a.interface.setup_closed(a)));
        Self {
            window,
            title,
            text,
            steps,
            trouble,
            start,
            language,
            quick: [reverse, smooth, back],
            login,
            login_row,
            more,
            main,
            started: Cell::new(false),
            to_main: Cell::new(false),
            opened: Cell::new(false),
        }
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    pub fn show(&self) {
        self.window.fit();
        self.window.show();
    }

    /// Shows the first settings, in the same window.
    pub fn start(&self) {
        self.started.set(true);
    }

    pub fn has_started(&self) -> bool {
        self.started.get()
    }

    /// Goes on where a window in another language was.
    pub fn follow(&self, old: &Self) {
        self.started.set(old.started.get());
        self.to_main.set(old.to_main.get());
        self.opened.set(old.opened.get());
        self.trouble.set_hidden(old.trouble.is_hidden());
        self.window.take_top_of(&old.window);
    }

    /// Closes System Settings if mou has opened it, because there is nothing left to do there.
    pub fn close_system_settings(&self) {
        if self.opened.replace(false) {
            for pid in programs::pids(SYSTEM_SETTINGS) {
                programs::quit(pid, false);
            }
        }
    }

    /// Offers help, because a first try was made.
    pub fn show_trouble(&self) {
        self.trouble.set_hidden(false);
        self.window.fit();
    }

    pub fn refresh(&self, app: &App) {
        let s = app.status();
        self.language.select(language_index(app.config().general.language));
        let missing = is_missing(s) || !self.started.get();
        let restart = s == Status::NeedsRestart;
        let (title, text, main) = if restart {
            let why = t("The permission is there, but macOS only accepts it after a restart.");
            (t("Almost there"), why, t("Restart mou"))
        } else if missing {
            let why =
                t("To change how the wheel, the pointer, and the buttons behave, mou needs your permission.");
            (t("Make your mouse yours"), why, t("Open System Settings"))
        } else {
            (t("Your mouse is ready"), t("Everything applies at once, and only to mice."), t("setup|Done"))
        };
        self.title.set(title);
        self.text.set(text);
        self.main.set_title(main);
        self.steps.set_hidden(!missing || restart);
        self.start.set_hidden(missing);
        self.more.view().set_hidden(missing);
        let c = app.config();
        let r = c.find_everyday().map(|i| c.rules[i].clone()).unwrap_or_default();
        let wheel = r.scroll.vertical.unwrap_or_default();
        let smooth = wheel.smooth.is_some_and(|s| s != Smoothing::Off);
        let back = r.buttons.back_forward.is_some_and(|b| b != BackForward::Off);
        for (switch, on) in self.quick.iter().zip([wheel.reverse == Some(true), smooth, back]) {
            switch.set(on);
        }
        if !missing {
            let item = login::status();
            self.login.set(item == LoginItem::On);
            self.login_row.set_hidden(item == LoginItem::Unavailable);
        }
        self.window.fit();
    }
}

/// The main button: whatever brings the user closer to a working mouse.
fn go_on(a: &App) {
    match a.status() {
        Status::NoPermission => {
            let Some(s) = a.interface.setup() else { return };
            let first = s.trouble.is_hidden();
            s.show_trouble();
            // Before macOS 27.3, the system's own message puts mou into the list and leads to System Settings. Later
            // versions want it to be added there by hand, and the message would only stay behind and have to be closed.
            if is_old() && first {
                permission::request();
                return;
            }
            if programs::pids(SYSTEM_SETTINGS).is_empty() {
                s.opened.set(true);
            }
            ui::open_url(permission::SETTINGS_URL);
        }
        Status::NeedsRestart => restart(),
        _ => a.interface.close_setup(),
    }
}

/// A switch for one setting of the rule for all mice.
fn quick(name: &str, set: fn(&mut Rule, bool)) -> Switch {
    Switch::new(name, move |on| {
        with(|a| {
            a.edit(|c| {
                let i = c.everyday_rule();
                set(&mut c.rules[i], on);
            });
        });
    })
}

/// The folder `mou.app`, if mou runs from one.
pub fn bundle() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let app = exe.parent()?.parent()?.parent()?;
    (app.extension()? == "app").then(|| app.to_path_buf())
}

/// The first time that macOS wants a new start, mou does it by itself. Returns false if that has not helped.
pub fn restart_once(open: bool) -> bool {
    let known = |a: String| a == AGAIN || a == crate::update::RELAUNCH;
    if bundle().is_none() || std::env::args().any(known) {
        return false;
    }
    restart_with(if open { &[AGAIN] } else { &[AGAIN, QUIETLY] });
    true
}

/// Starts a new copy, which waits for this one to end.
pub fn restart() {
    restart_with(&[]);
}

pub fn restart_with(args: &[&str]) {
    let Some(b) = bundle() else { return };
    let mut c = std::process::Command::new("/usr/bin/open");
    c.arg("-n");
    // `open` does not pass the environment on.
    if let Some(home) = std::env::var_os("MOU_HOME") {
        let mut v = std::ffi::OsString::from("MOU_HOME=");
        v.push(home);
        c.arg("--env").arg(v);
    }
    c.arg(b);
    if !args.is_empty() {
        c.arg("--args").args(args);
    }
    if c.spawn().is_ok() {
        ui::quit();
    }
}
