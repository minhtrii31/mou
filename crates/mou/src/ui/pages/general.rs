//! Language, start at login, shortcut, updates, files, and removal.

use crate::app::{App, Status, act, with};
use crate::ui::bind::{Builder, Range};
use crate::ui::settings::Page;
use crate::ui::{removal, transfer};
use mou_core::config::{Language, UpdateInterval};
use mou_core::text::t;
use mou_core::tf;
use mou_sys::login::{self, LoginItem};
use mou_sys::private::Feature;
use mou_sys::ui::{
    self, Align, Answer, Button, Checkbox, Label, Popup, Recorder, Slider, Style, Switch, TextField, View,
    app_icon, card, line, live_line, row, section, sections, spacer, wide,
};

pub fn open_file(f: &std::path::Path) {
    // A text editor in any case, even if another app claims TOML files.
    let ok = std::process::Command::new("/usr/bin/open").arg("-t").arg(f).status().is_ok_and(|s| s.success());
    if !ok {
        ui::reveal(f);
    }
}

/// The popup for the language. Also in the setup window, because it may be the first thing someone needs.
pub fn language_popup() -> Popup {
    let titles: Vec<&str> = Language::ALL.iter().map(|l| t(l.title())).collect();
    Popup::new(t("Language"), &titles, |i| {
        if let Some(l) = Language::ALL.get(i) {
            with(|a| a.edit(|c| c.general.language = *l));
        }
    })
}

pub fn language_index(l: Language) -> usize {
    Language::ALL.iter().position(|x| *x == l).unwrap_or(0)
}

fn button(title: &str, f: fn(&App)) -> Button {
    Button::new(title, move || act(f))
}

pub fn page() -> Page {
    let b = Builder::default();
    let mut groups =
        vec![about(&b), card(start(&b)), updates(&b), section(t("Settings file"), "", files(&b))];
    let missing: Vec<&str> = Feature::missing().into_iter().map(|f| t(f.title())).collect();
    if !missing.is_empty() {
        groups.push(card(vec![line(
            t("Not available on this version of macOS"),
            &tf!(
                "macOS has changed, so these features are off: {}. Everything else works.",
                missing.join(", ")
            ),
            None,
        )]));
    }
    groups.push(card(vec![line(
        t("Remove mou"),
        t("Shows what will be removed and asks first."),
        Some(button(t("Uninstall mou…"), removal::uninstall).into()),
    )]));
    Page { view: sections(26.0, groups), updates: b.finish() }
}

fn about(b: &Builder) -> View {
    let status = Label::new("", Style::Body);
    let toggle = Button::new("", || {
        with(|a| match a.status() {
            Status::Active => a.set_paused(true),
            _ => a.set_paused(false),
        });
    });
    let (s, c) = (status.clone(), toggle.clone());
    b.on_update(move |cx| {
        let now = cx.app.status();
        s.set(now.text());
        // Anything else is in the banner above the page.
        let normal = matches!(now, Status::Active | Status::Paused);
        s.view().set_hidden(!normal);
        c.view().set_hidden(!normal);
        c.set_title(match now {
            Status::Active => t("Pause"),
            _ => t("Resume"),
        });
    });
    row(
        14.0,
        Align::Center,
        vec![
            app_icon(64.0),
            sections(
                2.0,
                vec![
                    Label::new(&format!("mou {}", env!("CARGO_PKG_VERSION")), Style::Title).into(),
                    status.view(),
                    Label::new(t("mou only goes online for updates and collects no data."), Style::Note)
                        .into(),
                ],
            ),
            toggle.view(),
        ],
    )
}

fn start(b: &Builder) -> Vec<View> {
    let language = language_popup();
    let shortcut = Recorder::new(t("Panic shortcut"), |k| {
        if let Err(why) = k.as_hotkey() {
            ui::alert(t("This shortcut does not work"), &why, &[t("OK")], false, None);
            with(App::refresh);
            return;
        }
        with(|a| a.edit(|c| c.general.panic_shortcut = k));
    });
    let taken = Label::new("", Style::Warning);
    let login_switch = Switch::new(t("Open at login"), |on| {
        if let Err(e) = login::set(on) {
            ui::alert(t("The login item was not changed"), &e, &[t("OK")], false, None);
        }
        with(App::refresh);
    });
    let login_text = Label::new("", Style::Note);
    let login_button = Button::new(t("Open Login Items…"), login::open_settings);
    let taken_row = wide(taken.view());
    let rows = vec![
        line(t("Language"), "", Some(language.view())),
        live_line(
            t("Open at login"),
            Some(&login_text),
            Some(row(8.0, Align::Center, vec![login_button.view(), login_switch.view()])),
        ),
        line(
            t("Pause and resume with"),
            t(
                "Works everywhere and stops everything at once: held buttons are released, and the pointer gets its original speed.",
            ),
            Some(shortcut.view()),
        ),
        taken_row.clone(),
    ];
    b.on_update(move |cx| {
        language.select(language_index(cx.config.general.language));
        shortcut.set(Some(&cx.config.general.panic_shortcut));
        let failed: Vec<String> = cx.app.failed_shortcuts.borrow().iter().map(ui::pretty).collect();
        taken_row.set_hidden(failed.is_empty());
        taken.set(&tf!("Another program already uses {}.", failed.join(", ")));
        let item = login::status();
        login_switch.set(matches!(item, LoginItem::On | LoginItem::NeedsApproval));
        login_switch.set_enabled(item != LoginItem::Unavailable);
        login_text.view().set_hidden(!matches!(item, LoginItem::NeedsApproval | LoginItem::Unavailable));
        login_text.set(match item {
            LoginItem::NeedsApproval => t("Switched off in System Settings. Allow mou there."),
            _ => t("Only possible when mou runs as an app."),
        });
        login_button.view().set_hidden(item != LoginItem::NeedsApproval);
    });
    rows
}

fn updates(b: &Builder) -> View {
    let check = button(t("Check for Updates…"), App::check_updates);
    let status = Label::new("", Style::Note);
    let automatic = t("Automatically check for updates");
    let checks = Switch::new(automatic, |on| act(|a| a.edit(|c| c.general.check_updates = on)));
    let frequency = t("How often");
    let titles: Vec<_> = UpdateInterval::ALL.iter().map(|i| t(i.title())).collect();
    let interval = Popup::new(frequency, &titles, |i| {
        if let Some(&value) = UpdateInterval::ALL.get(i) {
            act(|a| a.edit(|c| c.general.update_interval = value));
        }
    });
    let interval_row = line(frequency, "", Some(interval.view()));
    let install = t("Automatically install updates");
    let installs = Switch::new(install, |on| act(|a| a.edit(|c| c.general.install_updates = on)));
    let rows = vec![
        live_line(t("Updates"), Some(&status), Some(check.view())),
        line(automatic, "", Some(checks.view())),
        interval_row.clone(),
        line(install, "", Some(installs.view())),
    ];
    b.on_update(move |cx| {
        let g = &cx.config.general;
        checks.set(g.check_updates);
        interval_row.set_hidden(!g.check_updates);
        if let Some(i) = UpdateInterval::ALL.iter().position(|&i| i == g.update_interval) {
            interval.select(i);
        }
        installs.set(g.install_updates);
        let message = cx.app.update_status_text();
        status.set(&message);
        status.view().set_hidden(message.is_empty());
        check.set_enabled(message.is_empty());
    });
    card(rows)
}

/// Returns the chosen button (update, later, or skip) and the preference for future updates.
pub fn offer_update(current: &str, new: &str, notes: &str, auto: bool) -> (usize, bool) {
    let install = Checkbox::new(t("Automatically install updates"), |_| {});
    install.set(auto);
    let version = tf!("You’re using mou {}.", current);
    let answer = Answer::ask(
        &tf!("mou {} is available", new),
        &format!("{version}\n\n{notes}"),
        &[t("Update"), t("Later"), t("Skip This Version")],
        false,
        Some((&install.view(), 310.0, 24.0)),
        Some(1),
    );
    (answer.0, install.is_on())
}

fn files(b: &Builder) -> View {
    let keep = Slider::new(t("Earlier versions to keep"), 1.0, 500.0, |v| {
        with(|a| a.edit(|c| c.general.keep_versions = v.round() as u32));
    });
    let limits = Range::new(1.0, 500.0, 50.0, "", 0);
    let keep_text = TextField::new(&tf!("{}, exact value", t("Earlier versions to keep")), "", move |text| {
        with(|a| match limits.parse(text) {
            Some(v) => a.edit(|c| c.general.keep_versions = v as u32),
            // Shows the old value again.
            None => a.refresh(),
        });
    });
    let synthetic = Switch::new(t("Also change scrolling from other programs"), |on| {
        with(|a| a.edit(|c| c.general.change_synthetic_events = on));
    });
    let path = Label::new("", Style::Code).selectable();
    let rows = vec![
        wide(sections(
            10.0,
            vec![
                path.view(),
                row(
                    8.0,
                    Align::Center,
                    vec![
                        button(t("Open in Text Editor"), |a| open_file(&a.store.borrow().paths().config())).into(),
                        button(t("Show in Finder"), |a| ui::reveal(&a.store.borrow().paths().config())).into(),
                        spacer(),
                    ],
                ),
                Label::new(
                    t("mou notices changes to this file at once. If it contains a mistake, the last valid settings stay in use."),
                    Style::Note,
                )
                .into(),
            ],
        )),
        line(
            t("From another mouse app"),
            t("Reads a JSON file with a list called “schemes” and never changes it."),
            Some(button(t("Import…"), transfer::import_json).into()),
        ),
        line(
            t("Copy of these settings"),
            "",
            Some(row(
                8.0,
                Align::Center,
                vec![
                    button(t("Import…"), transfer::import_mou).into(),
                    button(t("Export…"), transfer::export).into(),
                ],
            )),
        ),
        line(
            t("Earlier versions to keep"),
            "",
            Some(row(8.0, Align::Center, vec![keep.view(), keep_text.view().width(72.0)])),
        ),
        line(
            t("Also change scrolling from other programs"),
            t("Remote control and automation tools create such scrolling. Leave this off unless it feels wrong."),
            Some(synthetic.view()),
        ),
    ];
    b.on_update(move |cx| {
        let g = &cx.config.general;
        keep.set(g.keep_versions.into());
        keep.set_spoken(&g.keep_versions.to_string());
        keep_text.set(&g.keep_versions.to_string());
        synthetic.set(g.change_synthetic_events);
        path.set(&cx.app.store.borrow().paths().config().display().to_string());
    });
    card(rows)
}
