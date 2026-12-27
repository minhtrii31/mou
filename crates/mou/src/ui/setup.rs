//! The window for the first start: what mou needs and how to give it.

use super::art;
use super::pages::general::{language_index, language_popup};
use crate::app::{App, Status, act, with};
use mou_core::config::{BackForward, Rule, Smoothing};
use mou_core::text::{mac, t};
use mou_core::tf;
use mou_sys::ui::{
    self, Align, Button, Canvas, Label, Popup, Style, Switch, Symbol, View, Window, card, line, padded, row,
    scroller, section, sections, spacer, wide,
};
use mou_sys::{permission, prefs};
use std::cell::Cell;

pub struct Setup {
    window: Window,
    picture: Canvas,
    title: Label,
    text: Label,
    done: View,
    steps: View,
    restart: View,
    language: Popup,
    /// Reverse, smooth, and back and forward.
    quick: [Switch; 3],
    played: Cell<bool>,
}

/// The names in System Settings, which changed with macOS 27.3.
fn steps() -> (&'static str, Vec<(String, String)>) {
    let missing = tf!("If it is missing there: click +, choose mou, and click {}.", mac("Open"));
    let add = (t("Add mou to the list").to_string(), missing);
    if prefs::macos_version() < (27, 3) {
        let on = (t("Switch mou on").into(), t("Confirm with Touch ID or your password.").into());
        return (mac("Device Control and Data Access"), vec![add, on]);
    }
    let list = vec![
        add,
        (
            tf!("Choose “{}”", mac("Override System Protections")),
            tf!("With “{}”, mou would only work in the apps you pick.", mac("Choose Apps")),
        ),
        (
            t("Confirm what macOS asks").into(),
            tf!(
                "First the warnings, then “{}”, and at the end Touch ID or your password.",
                mac("Allow System & App Protection Override")
            ),
        ),
        (
            t("Check the switch").into(),
            tf!("“{}” has to be on for mou.", mac("Control Your Entire Mac and All Apps")),
        ),
    ];
    (mac("System & App Protection Override"), list)
}

const NUMBERS: [&str; 5] =
    ["1.circle.fill", "2.circle.fill", "3.circle.fill", "4.circle.fill", "5.circle.fill"];

fn step(i: usize, title: &str, note: &str) -> View {
    let s = Symbol::new(NUMBERS[i.min(4)], 20.0);
    s.tint(Some(art::TIDE));
    let mut texts = vec![Label::new(title, Style::Body).into()];
    if !note.is_empty() {
        texts.push(Label::new(note, Style::Note).into());
    }
    wide(row(12.0, Align::Center, vec![s.view(), sections(2.0, texts)]))
}

impl Setup {
    pub fn new() -> Self {
        let (pane, list) = steps();
        let mut rows =
            vec![step(0, t("Open System Settings"), &format!("{} › {pane}", mac("Privacy & Security")))];
        rows.extend(list.iter().enumerate().map(|(i, (title, note))| step(i + 1, title, note)));
        rows.push(line(
            t("It is switched on, but this window does not notice?"),
            t("Choose mou in the list, click −, and add it again. Then restart mou."),
            Some(Button::new(t("Restart mou"), restart).into()),
        ));
        rows.push(wide(row(
            8.0,
            Align::Center,
            vec![
                Button::new(t("Open System Settings"), || {
                    // Puts mou into the list, so that it does not have to be looked for.
                    permission::request();
                    ui::open_url(permission::SETTINGS_URL);
                })
                .large()
                .default()
                .into(),
                Button::new(t("Show mou in Finder"), || {
                    if let Some(p) = bundle() {
                        ui::reveal(&p);
                    }
                })
                .large()
                .into(),
                spacer(),
            ],
        )));
        let steps = section(
            t("One permission, once"),
            t(
                "This window notices when you are done. mou only goes online for updates. It never watches the keyboard or records what you do.",
            ),
            card(rows),
        );

        let restart = card(vec![line(
            t("Restart mou once"),
            t("The permission is there, but macOS only accepts it after a restart."),
            Some(Button::new(t("Restart mou"), restart).default().into()),
        )]);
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
        let start = section(
            t("Start with what you miss most"),
            t("Everything applies at once, and only to mice. You find the rest in the settings."),
            card(vec![
                line(
                    t("Reverse the wheel"),
                    t("The trackpad keeps its own direction."),
                    Some(reverse.view()),
                ),
                line(t("Smooth scrolling"), t("The page glides instead of jumping."), Some(smooth.view())),
                line(
                    t("Back and forward in every app"),
                    t("For the two buttons at the side of the mouse."),
                    Some(back.view()),
                ),
            ]),
        );
        let hints = card(vec![
            line(
                t("mou lives in the menu bar"),
                t("The mouse symbol at the top of the screen shows the battery and switches mou on and off."),
                None,
            ),
            line(
                t("If something feels wrong: ⌃⌥⌘P"),
                t("The shortcut pauses everything at once, wherever you are."),
                None,
            ),
        ]);
        let done = sections(18.0, vec![start, hints]);
        let picture = art::welcome();
        let title = Label::new("", Style::Large).centered();
        let text = Label::new("", Style::Body).centered();
        let language = language_popup();
        let content = sections(
            18.0,
            vec![
                sections(4.0, vec![title.view(), text.view()]),
                done.clone(),
                restart.clone(),
                steps.clone(),
            ],
        );
        let footer = padded(
            row(
                8.0,
                Align::Center,
                vec![
                    language.view().tip(t("Language")),
                    spacer(),
                    Button::new(t("Open Settings"), || act(|a| a.interface.show_settings(a, None))).into(),
                ],
            ),
            24.0,
            14.0,
        );
        let window = Window::new(t("Set Up mou"), (620.0, 820.0), true);
        window.hide_title();
        window.set_content(&sections(0.0, vec![picture.view(), scroller(content).min_height(200.0), footer]));
        Self {
            window,
            picture,
            title,
            text,
            done,
            steps,
            restart,
            language,
            quick: [reverse, smooth, back],
            played: Cell::new(false),
        }
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    pub fn show(&self) {
        self.window.show();
        if !self.played.replace(true) {
            self.picture.play(1.15);
        }
    }

    pub fn refresh(&self, app: &App) {
        let s = app.status();
        self.language.select(language_index(app.config().general.language));
        let (title, text) = match s {
            Status::Active => (t("Your mouse is ready"), t("Turn the wheel and feel the difference.")),
            Status::NeedsRestart => (t("Almost there"), t("One restart, and mou can begin.")),
            Status::NoPermission | Status::Starting => (
                t("Make your mouse yours"),
                t("To change how the wheel, the pointer, and the buttons behave, mou needs your permission."),
            ),
            _ => (s.text(), t("Your mouse works as without mou.")),
        };
        self.title.set(title);
        self.text.set(text);
        self.steps.set_hidden(s != Status::NoPermission);
        self.restart.set_hidden(s != Status::NeedsRestart);
        self.done.set_hidden(s != Status::Active);
        let c = app.config();
        let r = c.find_everyday().map(|i| c.rules[i].clone()).unwrap_or_default();
        let wheel = r.scroll.vertical.unwrap_or_default();
        let smooth = wheel.smooth.is_some_and(|s| s != Smoothing::Off);
        let back = r.buttons.back_forward.is_some_and(|b| b != BackForward::Off);
        for (switch, on) in self.quick.iter().zip([wheel.reverse == Some(true), smooth, back]) {
            switch.set(on);
        }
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

/// Starts a new copy, which waits for this one to end.
pub fn restart() {
    let Some(b) = bundle() else { return };
    let mut c = std::process::Command::new("/usr/bin/open");
    c.arg("-n");
    // `open` does not pass the environment on.
    if let Some(home) = std::env::var_os("MOU_HOME") {
        let mut v = std::ffi::OsString::from("MOU_HOME=");
        v.push(home);
        c.arg("--env").arg(v);
    }
    if c.arg(b).spawn().is_ok() {
        ui::quit();
    }
}
