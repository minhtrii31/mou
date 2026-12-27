//! The menu in the menu bar.

use super::art;
use crate::app::{App, Status, act, with};
use mou_core::text::t;
use mou_core::tf;
use mou_sys::ui::{self, Align, Item, Label, Style, Switch, Symbol, View, padded, row, sections, spacer};

pub fn build() -> Vec<Item> {
    with(items).unwrap_or_default()
}

/// The first row: what mou is doing, the mice with their batteries, and the switch.
fn head(a: &App) -> View {
    let s = a.status();
    let on = s == Status::Active;
    let symbol = Symbol::new(if on { "computermouse.fill" } else { "computermouse" }, 22.0);
    symbol.tint(on.then_some(art::TIDE));
    let mut lines = vec![Label::new(s.text(), Style::Heading).max_lines(2).view()];
    for m in a.mice() {
        if let Some(b) = m.battery {
            let text = tf!("{}: {} % battery", m.info.name, b.percent);
            lines.push(Label::new(&text, Style::Note).single_line().view());
        }
    }
    let mut parts = vec![symbol.view(), sections(1.0, lines), spacer()];
    // Where a switch alone does not help, the entry below leads on.
    if matches!(s, Status::Active | Status::Paused | Status::PausedAfterCrashes | Status::Broken) {
        let c = Switch::new(t("mou is on"), |on| {
            with(|a| a.set_paused(!on));
            ui::close_menu();
        });
        c.set(on);
        parts.push(c.view());
    }
    padded(row(10.0, Align::Center, parts), 14.0, 6.0).width(280.0)
}

fn items(a: &App) -> Vec<Item> {
    let mut out = vec![Item::Custom(head(a))];
    if let Some(e) = a.store.borrow().error() {
        let title = tf!("config.toml has a mistake in line {}", e.line);
        out.push(
            Item::action(title, || act(|a| a.interface.show_settings(a, None)))
                .with("exclamationmark.triangle", ""),
        );
    }
    out.push(Item::Separator);
    if matches!(a.status(), Status::NoPermission | Status::NeedsRestart) {
        out.push(Item::action(t("Set Up mou…"), || act(|a| a.interface.show_setup(a))).with("checklist", ""));
        out.push(Item::Separator);
    }
    let config = a.config();
    if !config.profiles.is_empty() {
        let manual = a.state.borrow().content().profile.clone();
        let now = a.profile();
        let automatic = match (&manual, &now) {
            (None, Some(p)) => tf!("Automatic (now {})", p),
            _ => t("Automatic").into(),
        };
        let mut items = vec![Item::choice(automatic, manual.is_none(), || {
            with(|a| a.set_profile(None));
        })];
        items.push(Item::Separator);
        items.extend(config.profiles.iter().map(|p| {
            let name = p.name.clone();
            Item::choice(p.name.clone(), manual.as_ref() == Some(&p.name), move || {
                with(|a| a.set_profile(Some(name.clone())));
            })
        }));
        out.push(Item::Sub { title: t("Profile").into(), items });
        out.push(Item::Separator);
    }
    if let Some((id, name)) = a.app_to_adjust().filter(|_| a.status() == Status::Active) {
        let off = config.is_off_in(&id);
        let title = if off { tf!("mou Is Off in {}", name) } else { tf!("Only in {}", name) };
        let (id2, name2) = (id.clone(), name.clone());
        let items = vec![
            Item::action(t("Own Settings…"), move || {
                with(|a| {
                    let mut i = 0;
                    a.edit(|c| {
                        c.set_off_in(&id, &name, false);
                        i = c.app_rule(&id, &name);
                    });
                    a.interface.show_settings(a, Some("scrolling"));
                    a.interface.select(a, i);
                });
            }),
            Item::choice(t("Turn mou Off"), off, move || {
                with(|a| a.edit(|c| c.set_off_in(&id2, &name2, !off)));
            }),
        ];
        out.push(Item::Sub { title, items });
        out.push(Item::Separator);
    }
    out.push(
        Item::action(t("Settings…"), || act(|a| a.interface.show_settings(a, None))).with("gearshape", ","),
    );
    out.push(
        Item::action(t("Inspector"), || {
            with(|a| a.interface.show_settings(a, Some("inspector")));
        })
        .with("waveform.path.ecg", ""),
    );
    out.push(Item::Separator);
    out.push(Item::action(t("Quit mou"), ui::quit).with("", "q"));
    out
}
