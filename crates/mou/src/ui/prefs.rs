//! The settings window: language, start at login, shortcut, updates, files, and removal.

use super::banner::Banner;
use super::bind::{Builder, Cx, Range, Updates};
use super::{removal, report, transfer, undo};
use crate::app::{App, act, with};
use mou_core::config::{Language, UpdateInterval};
use mou_core::text::t;
use mou_core::tf;
use mou_sys::login::{self, LoginItem};
use mou_sys::private::Feature;
use mou_sys::ui::{
    self, Align, Button, Checkbox, Holder, Label, Offer, Popup, Recorder, Slider, Spinner, Style, Switch,
    Tab, Tabs, TextField, View, Window, app_icon, card, line, live_line, row, section, sections, spacer,
    warning, wide,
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

/// With a longer name for VoiceOver, because the short title is only clear next to its row.
fn named(title: &str, name: &str, f: fn(&App)) -> View {
    let b = button(title, f);
    b.set_name(name);
    b.view()
}

/// Every row fits into this in both languages.
const WIDTH: f64 = 500.0;

const TABS: usize = 3;

/// Makes the content of a tab.
type Build = fn(&Builder) -> View;

pub struct Prefs {
    tabs: Tabs,
    panes: Vec<(&'static str, Updates, Holder)>,
    banner: Banner,
}

impl Prefs {
    pub fn new() -> Self {
        let tab = |id, title: &str, symbol| Tab { id, title: title.into(), symbol };
        let parts: [(Tab, Build); TABS] = [
            (tab("general", t("General"), "gearshape"), general),
            (tab("updates", t("Updates"), "arrow.down.circle"), updates),
            (tab("advanced", t("Advanced"), "gearshape.2"), advanced),
        ];
        let (mut panes, mut views) = (Vec::new(), Vec::new());
        for (tab, build) in parts {
            let b = Builder::default();
            let (banner, content) = (Holder::default(), build(&b));
            // Hidden only later, it would leave its gap when the tab opens for the first time.
            banner.view().set_hidden(true);
            panes.push((tab.id, b.finish(), banner.clone()));
            views.push((tab, sections(20.0, vec![banner.view(), content])));
        }
        let tabs = Tabs::new(WIDTH, views);
        // The new tab may have been away while things changed.
        tabs.on_tab(|_| act(App::refresh));
        tabs.window().on_undo(|| with(undo::can_undo) == Some(true), || act(undo::undo));
        tabs.window().on_close(|| {
            act(|a| {
                a.save_now();
                a.interface.prefs_closed();
            });
        });
        Self { tabs, panes, banner: Banner::new() }
    }

    pub fn window(&self) -> &Window {
        self.tabs.window()
    }

    pub fn current(&self) -> &'static str {
        self.tabs.current()
    }

    pub fn show(&self, app: &App, tab: Option<&str>) {
        self.window().finish_editing();
        if let Some(t) = tab {
            self.tabs.select(t);
        }
        self.refresh(app);
        self.window().show();
    }

    pub fn refresh(&self, app: &App) {
        let config = app.config();
        let cx = Cx::new(app, &config, app.interface.selected());
        let mistake = self.banner.update_mistake(app);
        let open = self.current();
        for (_, updates, banner) in self.panes.iter().filter(|p| p.0 == open) {
            banner.set(self.banner.view());
            banner.view().set_hidden(!mistake);
            updates.run(&cx, mistake);
        }
        self.tabs.fit();
    }
}

fn general(b: &Builder) -> View {
    let mut groups = vec![card(start(b))];
    let missing: Vec<&str> = Feature::missing().into_iter().map(|f| t(f.title())).collect();
    if !missing.is_empty() {
        let text = tf!(
            "macOS has changed, so these features are off: {}. Everything else works.",
            missing.join(", ")
        );
        groups.push(card(vec![wide(warning(&Label::new(&text, Style::Body)))]));
    }
    sections(20.0, groups)
}

pub fn set_login(on: bool) {
    if let Err(e) = login::set(on) {
        ui::alert(t("The login item was not changed"), &e, &[t("OK")], false, None);
    }
    with(App::refresh);
}

fn start(b: &Builder) -> Vec<View> {
    let language = language_popup();
    let shortcut = Recorder::new(t("Pause and resume with"), |k| {
        if let Err(why) = k.as_hotkey() {
            ui::alert(t("This shortcut does not work"), &why, &[t("OK")], false, None);
            with(App::refresh);
            return;
        }
        with(|a| a.edit(|c| c.general.panic_shortcut = k));
    });
    let taken = Label::new("", Style::Body);
    let icon = Switch::new(t("Show mou in the menu bar"), |on| {
        act(|a| a.edit(|c| c.general.menu_bar_icon = on));
    });
    let login_switch = Switch::new(t("Open at login"), set_login);
    let login_text = Label::new("", Style::Note);
    let login_button = Button::new(t("Open Login Items…"), login::open_settings);
    let taken_row = wide(warning(&taken));
    let rows = vec![
        line(t("Language"), "", Some(b.edits(language.view()))),
        live_line(
            t("Open at login"),
            Some(&login_text),
            Some(row(8.0, Align::Center, vec![login_button.view(), login_switch.view()])),
        ),
        line(
            t("Show mou in the menu bar"),
            t("Without the icon, open mou again to see its window."),
            Some(b.edits(icon.clone().into())),
        ),
        line(
            t("Pause and resume with"),
            t(
                "Works everywhere and stops everything at once: held buttons are released, and the pointer gets its original speed.",
            ),
            Some(b.edits(shortcut.view())),
        ),
        taken_row.clone(),
    ];
    b.on_update(move |cx| {
        language.select(language_index(cx.config.general.language));
        icon.set(cx.config.general.menu_bar_icon);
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
    let busy = Spinner::new();
    let version = Label::new(&format!("mou {}", env!("CARGO_PKG_VERSION")), Style::Heading);
    let about = row(
        12.0,
        Align::Center,
        vec![app_icon(48.0), sections(2.0, vec![version.view(), status.view()]), busy.view(), check.view()],
    );
    let automatic = t("Automatically check for updates");
    let checks = Switch::new(automatic, |on| act(|a| a.edit(|c| c.general.check_updates = on)));
    let frequency = t("How often");
    let titles: Vec<_> = UpdateInterval::ALL.iter().map(|i| t(i.title())).collect();
    let interval = Popup::new(frequency, &titles, |i| {
        if let Some(&value) = UpdateInterval::ALL.get(i) {
            act(|a| a.edit(|c| c.general.update_interval = value));
        }
    });
    let interval_row = line(frequency, "", Some(b.edits(interval.view())));
    let install = t("Automatically install updates");
    let installs = Switch::new(install, |on| act(|a| a.edit(|c| c.general.install_updates = on)));
    let rows = vec![
        line(automatic, "", Some(b.edits(checks.clone().into()))),
        interval_row.clone(),
        line(install, "", Some(b.edits(installs.clone().into()))),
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
        let idle = message.is_empty();
        busy.spin(!idle);
        let last = cx.app.update_result();
        let rest = last.as_deref().unwrap_or(t("mou only goes online for updates and collects no data."));
        status.set(if idle { rest } else { &message });
        check.set_enabled(idle);
    });
    let problem = line(
        t("Something does not work?"),
        t("Shows what the report says and asks first."),
        Some(button(t("Report a Problem…"), report::open).into()),
    );
    sections(20.0, vec![card(vec![wide(about)]), card(rows), card(vec![problem])])
}

/// Returns the chosen button (update, later, or skip) and the preference for future updates.
pub fn offer_update(current: &str, new: &str, notes: &str, auto: bool) -> (usize, bool) {
    let install = Checkbox::new(t("Automatically install updates"), |_| {});
    install.set(auto);
    let answer = Offer {
        title: &tf!("mou {} is available", new),
        note: &tf!("You’re using mou {}.", current),
        text: notes,
        check: &install,
        buttons: [t("Update"), t("Later"), t("Skip This Version")],
    }
    .ask();
    (answer.0, install.is_on())
}

fn advanced(b: &Builder) -> View {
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
            Some(named(t("Import…"), t("Import from another mouse app"), transfer::import_json)),
        ),
        line(
            t("Copy of these settings"),
            "",
            Some(row(
                8.0,
                Align::Center,
                vec![
                    named(t("Import…"), t("Import a copy of the settings"), transfer::import_mou),
                    named(t("Export…"), t("Export a copy of the settings"), transfer::export),
                ],
            )),
        ),
        line(
            t("Earlier versions to keep"),
            "",
            Some(b.edits(row(8.0, Align::Center, vec![keep.view(), keep_text.view().width(72.0)]))),
        ),
        line(
            t("Also change scrolling from other programs"),
            t("Remote control and automation tools create such scrolling. Leave this off unless it feels wrong."),
            Some(b.edits(synthetic.view())),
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
    let remove = line(
        t("Remove mou"),
        t("Shows what will be removed and asks first."),
        Some(button(t("Uninstall mou…"), removal::uninstall).into()),
    );
    sections(20.0, vec![section(t("Settings file"), "", card(rows)), card(vec![remove])])
}
