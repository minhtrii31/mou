//! What the icon in the menu bar opens, and the main menu.

use super::{setup, window};
use crate::app::{App, Status, act, with};
use mou_core::text::t;
use mou_core::tf;
use mou_sys::ui::{Item, Menu, Standard};

/// The rows below the switch of the panel that the icon opens.
pub fn build() -> Vec<Item> {
    with(items).unwrap_or_default()
}

/// Pausing and going on, or what has to happen before that is possible.
fn power(a: &App) -> Item {
    match a.status() {
        Status::Active => Item::action(t("Pause mou"), || act(|a| window::switch(a, false))),
        Status::Paused | Status::PausedAfterCrashes => {
            Item::action(t("Resume mou"), || act(|a| window::switch(a, true)))
        }
        Status::Broken => Item::action(t("Restart mou"), setup::restart),
        Status::NoPermission | Status::NeedsRestart => {
            Item::action(t("Set Up mou…"), || act(|a| a.interface.show_setup(a, true)))
        }
        Status::Starting => Item::action(t("Pause mou"), || {}).enabled(false),
    }
}

/// The switch at the top was used.
pub fn switch(on: bool) {
    act(move |a| window::switch(a, on));
}

/// What the switch at the top says. `None` where a switch cannot help.
pub fn state() -> (String, Option<bool>) {
    with(|a| {
        let s = a.status();
        let on = match s {
            Status::Active => Some(true),
            Status::Paused | Status::PausedAfterCrashes => Some(false),
            _ => None,
        };
        (window::brief(s).to_string(), on)
    })
    .unwrap_or_default()
}

fn items(a: &App) -> Vec<Item> {
    let mut out = Vec::new();
    if state().1.is_none() {
        out.push(power(a).symbol("arrow.right.circle"));
    }
    if let Some(e) = a.store.borrow().error() {
        let title = tf!("config.toml has a mistake in line {}", e.line);
        out.push(Item::action(title, || act(|a| a.interface.show_window(a, None))).warning());
    }
    out.push(Item::Separator);
    if setup::is_missing(a.status()) {
        // Everything else has to wait for the permission.
        out.extend([settings().symbol("gearshape"), Item::Separator, quit()]);
        return out;
    }
    let before = out.len();
    let config = a.config();
    if let Some((id, name)) = a.app_to_adjust().filter(|_| a.status() == Status::Active) {
        let off = config.is_off_in(&id);
        let (title, symbol) = if off {
            (tf!("Use mou in {} Again", name), "play.circle")
        } else {
            (tf!("Turn Off in {}", name), "pause.circle")
        };
        let (id2, name2) = (id.clone(), name.clone());
        let own = Item::action(tf!("Settings for {}…", name), move || {
            with(|a| {
                let mut i = 0;
                a.edit(|c| {
                    c.set_off_in(&id, &name, false);
                    i = c.app_rule(&id, &name);
                });
                a.interface.show_window(a, Some("scrolling"));
                a.interface.select(a, i);
            });
        });
        let switch = Item::action(title, move || {
            with(|a| a.edit(|c| c.set_off_in(&id2, &name2, !off)));
        });
        out.extend([own.symbol("slider.horizontal.3"), switch.symbol(symbol)]);
    }
    if !config.profiles.is_empty() {
        out.push(profiles(a));
    }
    if out.len() > before {
        out.push(Item::Separator);
    }
    let before = out.len();
    for m in a.mice() {
        if let Some(b) = m.battery {
            let open = || act(|a| a.interface.show_window(a, Some("devices")));
            let mouse = Item::action(m.info.name.clone(), open).symbol("computermouse");
            out.push(mouse.badge(tf!("{} %", b.percent)));
        }
    }
    if out.len() > before {
        out.push(Item::Separator);
    }
    out.push(Item::action(t("Open mou"), || act(|a| a.interface.show_window(a, None))).symbol("macwindow"));
    out.push(settings().symbol("gearshape"));
    out.extend([Item::Separator, quit()]);
    out
}

/// With a symbol like the other entries, so that all titles begin at the same place.
fn quit() -> Item {
    Item::action(t("Quit mou"), mou_sys::ui::quit).key("q").symbol("power")
}

fn profiles(a: &App) -> Item {
    let manual = a.state.borrow().content().profile.clone();
    let now = manual.clone().or(a.profile().map(|p| p.to_string()));
    let automatic = match (&manual, &a.profile()) {
        (None, Some(p)) => tf!("Automatic (now {})", p),
        _ => t("Automatic").into(),
    };
    let mut items =
        vec![Item::choice(automatic, manual.is_none(), || act(|a| a.set_profile(None))), Item::Separator];
    items.extend(a.config().profiles.iter().map(|p| {
        let name = p.name.clone();
        Item::choice(p.name.clone(), manual.as_ref() == Some(&p.name), move || {
            with(|a| a.set_profile(Some(name.clone())));
        })
    }));
    Item::sub(t("Profile"), items).symbol("person.crop.circle").badge(now.unwrap_or_default())
}

fn settings() -> Item {
    Item::action(t("Settings…"), || act(|a| a.interface.show_settings(a, None))).key(",")
}

/// The menus at the top of the screen while a window of mou is in front.
pub fn main_menu() -> Vec<(&'static str, Menu)> {
    let standard = |all: &[Standard]| all.iter().map(|s| Item::Standard(*s)).collect::<Vec<_>>();
    let mut edit = standard(&[Standard::Undo, Standard::Redo]);
    edit.push(Item::Separator);
    edit.extend(standard(&[Standard::Cut, Standard::Copy, Standard::Paste, Standard::SelectAll]));
    let mut windows = standard(&[Standard::Close, Standard::Minimize, Standard::Zoom]);
    windows.push(Item::Separator);
    windows.extend(standard(&[Standard::AllToFront]));
    vec![
        ("mou", Menu::Live(Box::new(|| with(app_menu).unwrap_or_default()))),
        (t("menu|Edit"), Menu::Fixed(edit)),
        (t("menu|View"), Menu::Live(Box::new(|| with(view_menu).unwrap_or_default()))),
        (t("menu|Window"), Menu::Windows(windows)),
    ]
}

fn app_menu(a: &App) -> Vec<Item> {
    vec![
        Item::Standard(Standard::About),
        Item::action(t("Check for Updates…"), || {
            with(|a| {
                // Shows how far it is.
                a.interface.show_settings(a, Some("updates"));
                a.check_updates();
            });
        })
        .enabled(a.update_status_text().is_empty()),
        Item::Separator,
        settings(),
        Item::Separator,
        power(a),
        Item::Separator,
        Item::Standard(Standard::Hide),
        Item::Standard(Standard::HideOthers),
        Item::Standard(Standard::ShowAll),
        Item::Separator,
        Item::Standard(Standard::Quit),
    ]
}

/// The keys that open a page together with Command.
const KEYS: [&str; window::PAGES.len()] = ["1", "2", "3", "4", "5", "6", "7"];

fn view_menu(a: &App) -> Vec<Item> {
    let open = a.interface.open_page();
    let pages = window::PAGES.into_iter().zip(window::titles()).zip(KEYS);
    let mut out: Vec<Item> = pages
        .map(|((id, title), key)| {
            Item::choice(title, open == Some(id), move || act(|a| a.interface.show_window(a, Some(id))))
                .key(key)
                .enabled(!setup::is_missing(a.status()))
        })
        .collect();
    let hidden = a.interface.is_sidebar_hidden();
    let title = if hidden == Some(true) { t("Show Sidebar") } else { t("Hide Sidebar") };
    out.push(Item::Separator);
    out.push(
        Item::action(title, move || act(|a| a.interface.hide_sidebar(hidden == Some(false))))
            .key("^s")
            .enabled(hidden.is_some()),
    );
    out
}
