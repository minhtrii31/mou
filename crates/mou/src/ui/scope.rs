//! For whom the settings on a page are: choosing a rule, and making a new one from what is there now.

use crate::app::{App, act, with};
use crate::ui::bind::rule_title;
use mou_core::config::{Config, DeviceMatch, Rule, When};
use mou_core::text::t;
use mou_core::types::DeviceKind;
use mou_sys::app as programs;
use mou_sys::ui::{Item, choose_file};
use std::path::Path;

/// The rule for exactly this case. Added at the end if there is none.
fn rule_when(c: &mut Config, when: When, name: &str) -> usize {
    c.rules.iter().position(|r| r.when == when && !r.is_off_switch()).unwrap_or_else(|| {
        c.rules.push(Rule { name: name.into(), when, ..Default::default() });
        c.rules.len() - 1
    })
}

fn go_to(find: impl FnOnce(&mut Config) -> usize) {
    act(|a| {
        let mut at = None;
        a.edit(|c| at = Some(find(c)));
        if let Some(i) = at {
            a.interface.select(a, i);
        }
    });
}

/// The settings for mice in one app.
fn for_app(id: &str, name: &str) {
    go_to(|c| c.app_rule(id, name));
}

/// The name of an app, or its ID if this Mac does not have it.
pub fn app_name(id: &str) -> String {
    let running = programs::list().into_iter().find(|a| a.1 == id).map(|a| a.0);
    running.or_else(|| programs::name_of(id)).unwrap_or_else(|| id.to_string())
}

/// The ID of a running app with this name, or the text as it is.
pub fn app_id(name: &str) -> String {
    let same = |a: &(String, String)| a.0.to_lowercase() == name.to_lowercase();
    programs::list().into_iter().find(same).map_or_else(|| name.to_string(), |a| a.1)
}

/// Lets the user look for an app that is not running. Its ID counts everywhere, a path only for programs without one.
pub fn choose_app() -> Option<String> {
    let f = choose_file(t("Choose an app or program."), Some(Path::new("/Applications")))?;
    let path = f.to_string_lossy().into_owned();
    Some(programs::id_at(&path).unwrap_or(path))
}

/// The running apps, and a way to any other one.
pub fn app_items(chosen: impl Fn(String) + Clone + 'static) -> Vec<Item> {
    let mut items: Vec<Item> = programs::list()
        .into_iter()
        .map(|(name, id)| {
            let chosen = chosen.clone();
            Item::action(name, move || chosen(id.clone()))
        })
        .collect();
    items.push(Item::Separator);
    items.push(Item::action(t("Choose Another App…"), move || {
        if let Some(id) = choose_app() {
            chosen(id);
        }
    }));
    items
}

/// The names of the connected displays, each once.
pub fn displays(a: &App) -> Vec<String> {
    let mut names: Vec<String> = a.displays().into_iter().map(|d| d.name).collect();
    names.sort();
    names.dedup();
    names
}

/// What settings of their own can be made for.
pub fn new_items(a: &App) -> Vec<Item> {
    let mice = a.mice();
    let twins = |name: &str| mice.iter().filter(|m| m.info.name == name).count() > 1;
    let devices = mice.iter().map(|m| {
        let d = m.info.clone();
        let title = if twins(&d.name) {
            format!("{} ({:04x}:{:04x})", d.name, d.vendor, d.product)
        } else {
            d.name.clone()
        };
        Item::action(title, move || {
            act(|a| {
                if let Some(i) = a.rule_for(&d) {
                    a.interface.select(a, i);
                }
            });
        })
    });
    let on_display = displays(a).into_iter().map(|name| {
        Item::action(name.clone(), move || {
            let when = When { display: vec![name.clone()], ..When::mice() };
            go_to(|c| rule_when(c, when, &name));
        })
    });
    let mut items = vec![Item::sub(t("An App"), app_items(|id| for_app(&id, &app_name(&id))))];
    let devices: Vec<Item> = devices.collect();
    if !devices.is_empty() {
        items.push(Item::sub(t("A Device"), devices));
    }
    items.push(Item::sub(t("A Display"), on_display.collect()));
    items
}

/// The same for the page with the rules, where more general ones can be made, too.
pub fn all_new_items(a: &App) -> Vec<Item> {
    let general = |title: &'static str, name: &'static str, device: DeviceMatch| {
        Item::action(title, move || {
            act(|a| {
                let when = When { device: device.clone(), ..Default::default() };
                a.edit(|c| c.rules.push(Rule { name: name.into(), when, ..Default::default() }));
                a.interface.select(a, a.config().rules.len().saturating_sub(1));
            });
        })
    };
    let of = |kind| DeviceMatch { kind: Some(kind), ..Default::default() };
    let mut items = vec![Item::Header(t("New settings for").into())];
    items.extend(new_items(a));
    items.push(Item::Separator);
    items.push(general(t("All Mice"), "All mice", of(DeviceKind::Mouse)));
    items.push(general(t("All Trackpads"), t("All trackpads"), of(DeviceKind::Trackpad)));
    items.push(general(t("Every Device"), t("Every device"), DeviceMatch::default()));
    items
}

/// The menu in the toolbar: the rules, and what else could get settings of its own.
pub fn menu() -> Vec<Item> {
    with(|a| {
        let config = a.config();
        let now = a.interface.selected();
        let mut items = vec![Item::Header(t("Change the settings for").into())];
        items.extend(config.rules.iter().enumerate().map(|(i, r)| {
            Item::choice(rule_title(i, r), i == now, move || act(|a| a.interface.select(a, i)))
        }));
        // A file with a mistake must not be written.
        if a.store.borrow().error().is_none() {
            items.push(Item::Header(t("New settings for").into()));
            items.extend(new_items(a));
        }
        items.push(Item::Separator);
        items.push(Item::action(t("Show All Rules"), || {
            act(|a| a.interface.show_window(a, Some("rules")));
        }));
        items
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_choice_twice_leads_to_the_same_rule() {
        let mut c = Config::default();
        let before = c.rules.len();
        let when = When { display: vec!["Studio".into()], ..When::mice() };
        let first = rule_when(&mut c, when.clone(), "Studio");
        assert_eq!(rule_when(&mut c, when, "Studio"), first);
        assert_eq!(c.rules.len(), before + 1);
    }
}
