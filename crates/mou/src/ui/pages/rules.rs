//! Which settings apply where: rules with their conditions, and profiles.

use crate::app::{App, act, with};
use crate::ui::bind::{Builder, Cx, edit_rule, rule_title};
use crate::ui::scope::{self, app_id, app_name};
use crate::ui::window::Page;
use mou_core::action::Action;
use mou_core::config::{Config, DeviceMatch, Profile, Rule, When};
use mou_core::text::{sentence, t};
use mou_core::tf;
use mou_core::types::DeviceKind;
use mou_sys::app as running;
use mou_sys::ui::{
    self, Align, Button, Item, List, MenuButton, Popup, Recorder, Row, Sign, Switch, TextField, Tokens, View,
    card, empty, line, padded, row, section, sections, spacer,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub fn page() -> Page {
    let b = Builder::default();
    let when = section(
        t("When this rule applies"),
        t(
            "For scrolling and buttons, the app is the one under the pointer. For the pointer speed, it is the app in front.",
        ),
        conditions(&b),
    );
    // Without a rule there is nothing to describe.
    let form = when.clone();
    b.on_update(move |cx| form.set_hidden(cx.config.rules.is_empty()));
    let view = sections(
        26.0,
        vec![
            section(
                "",
                t(
                    "All rules that apply are combined from top to bottom. If two set the same thing, the lower one wins.",
                ),
                rules(&b),
            ),
            when,
            section(
                t("Profiles"),
                t(
                    "A profile switches a set of rules on and off: from the menu bar, with a shortcut, with a mouse button, or with an app. Choose it above in the rules that belong to it.",
                ),
                profiles(&b),
            ),
        ],
    );
    b.edits(view.clone());
    Page { view, updates: b.finish() }
}

/// Where a rule counts, as a sentence.
pub fn describe_rule(r: &Rule) -> String {
    let text = describe(&r.when);
    sentence(&if r.is_off_switch() { tf!("mou is off: {}", text) } else { text })
}

/// What a rule changes, for the list.
fn areas(r: &Rule) -> String {
    let empty = Rule::default();
    let all = [
        (r.scroll != empty.scroll, t("Scrolling")),
        (r.pointer != empty.pointer, t("Pointer")),
        (r.buttons != empty.buttons, t("Buttons")),
        (r.hardware != empty.hardware, t("Device")),
    ];
    all.into_iter().filter(|a| a.0).map(|a| a.1).collect::<Vec<_>>().join(", ")
}

/// Opens the first page on which the rule changes something.
fn open_settings(a: &App) {
    let empty = Rule::default();
    let page = a.config().rules.get(a.interface.selected()).map_or("scrolling", |r| {
        if r.scroll != empty.scroll {
            "scrolling"
        } else if r.buttons != empty.buttons {
            "buttons"
        } else if r.pointer != empty.pointer {
            "pointer"
        } else {
            "scrolling"
        }
    });
    a.interface.show_window(a, Some(page));
}

/// The conditions of a rule in words.
fn describe(w: &When) -> String {
    let mut out = Vec::new();
    if let Some(p) = &w.profile {
        out.push(tf!("profile “{}”", p));
    }
    if !w.device.is_empty() {
        out.push(device_title(&w.device));
    }
    if !w.app.is_empty() {
        out.push(tf!("in {}", w.app.iter().map(|a| app_name(a)).collect::<Vec<_>>().join(", ")));
    }
    if !w.display.is_empty() {
        out.push(tf!("on {}", w.display.join(", ")));
    }
    if out.is_empty() { t("always, also for the trackpad").into() } else { out.join(", ") }
}

fn device_title(d: &DeviceMatch) -> String {
    let base = match (&d.name, d.kind, d.vendor, d.product) {
        (Some(n), ..) => n.clone(),
        (None, Some(DeviceKind::Mouse), None, None) => t("all mice").into(),
        (None, Some(DeviceKind::Trackpad), None, None) => t("all trackpads").into(),
        (None, _, v, p) => {
            tf!("device {}", format!("{:04x}:{:04x}", v.unwrap_or(0), p.unwrap_or(0)))
        }
    };
    if d.port.is_some() { tf!("{} (this USB port)", base) } else { base }
}

const fn symbol(w: &When) -> &'static str {
    if !w.app.is_empty() {
        "macwindow"
    } else if !w.display.is_empty() {
        "display"
    } else if matches!(w.device.kind, Some(DeviceKind::Trackpad)) {
        "rectangle.and.hand.point.up.left"
    } else {
        "computermouse"
    }
}

fn rules(b: &Builder) -> View {
    let table = List::new(t("Rules, applied from top to bottom"), true, 6, |i| {
        if let Some(i) = i {
            with(|a| a.interface.select(a, i));
        }
    });
    let list = table.clone();
    b.on_update(move |cx| {
        let rows = cx.config.rules.iter().enumerate().map(|(i, r)| {
            let (title, note) = (rule_title(i, r), describe_rule(r));
            // The name often says it already.
            let note = if note.to_lowercase() == title.to_lowercase() { String::new() } else { note };
            Row {
                symbol: symbol(&r.when),
                title,
                note,
                extra: areas(r),
                dim: !r.enabled,
                ..Default::default()
            }
        });
        list.set(rows.collect(), Some(cx.selected));
    });
    table.on_open(|_| act(open_settings));
    let new = || {
        let b = MenuButton::new(t("Add a rule"), || with(scope::all_new_items).unwrap_or_default());
        b.set_title(t("New Rule"));
        b.view()
    };
    let open = Button::new(t("Show Its Settings"), || act(open_settings));
    let copy = Button::new(t("Duplicate"), || {
        with(|a| {
            let i = a.interface.selected();
            a.edit(|c| {
                if let Some(r) = c.rules.get(i) {
                    let r = Rule { name: tf!("{} copy", rule_title(i, r)), ..r.clone() };
                    c.rules.insert(i + 1, r);
                }
            });
            a.interface.select(a, i + 1);
        });
    });
    let take_out = || {
        with(|a| {
            let i = a.interface.selected();
            a.edit(|c| {
                if i < c.rules.len() {
                    c.rules.remove(i);
                }
            });
        });
    };
    let remove = Button::symbol("minus", t("Remove the rule"), take_out);
    table.on_delete(move |_| take_out());
    let none = empty(
        "square.3.layers.3d",
        t("No rules"),
        t("Without a rule, mou changes nothing. Add one to begin."),
        vec![new()],
    );
    let (list, nothing) = (table.view(), none.clone());
    let shift = |by: isize| {
        with(|a| {
            let i = a.interface.selected();
            let count = a.config().rules.len();
            if let Some(to) = i.checked_add_signed(by).filter(|t| *t < count) {
                a.edit(|c| c.rules.swap(i, to));
                a.interface.select(a, to);
            }
        });
    };
    let (up, down) = (
        Button::symbol("arrow.up", t("Move the rule up"), move || shift(-1)),
        Button::symbol("arrow.down", t("Move the rule down"), move || shift(1)),
    );
    let foot = row(
        6.0,
        Align::Center,
        vec![new(), remove.view(), up.view(), down.view(), copy.view(), spacer(), open.view()],
    );
    let foot = padded(foot, 10.0, 8.0);
    let bar = foot.clone();
    b.on_update(move |cx| {
        let count = cx.config.rules.len();
        list.set_hidden(count == 0);
        nothing.set_hidden(count > 0);
        bar.set_hidden(count == 0);
        up.set_enabled(cx.selected > 0);
        down.set_enabled(cx.selected + 1 < count);
    });
    card(vec![sections(0.0, vec![none, table.view()]), foot])
}

/// All controls of a form begin at the same place, so they share this width.
const FORM: f64 = 300.0;
/// The popups that add something to a list.
const ADD: f64 = 104.0;

/// A list of apps by their names, with a menu to add one.
fn apps_field(
    name: &str,
    placeholder: &str,
    store: impl Fn(Vec<String>) + 'static,
    add: impl Fn(String) + Clone + 'static,
) -> (Tokens, View) {
    let known = || running::list().into_iter().map(|a| a.0).collect();
    let list = Tokens::new(name, placeholder, FORM - 8.0 - ADD, app_name, app_id, known, store);
    let menu = MenuButton::new(t("Add an app"), move || scope::app_items(add.clone()));
    menu.set_title(t("Add…"));
    let both = row(8.0, Align::Center, vec![list.view(), menu.view().width(ADD)]);
    (list, both)
}

fn conditions(b: &Builder) -> View {
    let enabled = Switch::new(t("Use this rule"), |on| edit_rule(|r| r.enabled = on));
    let name = TextField::new(t("Name of the rule"), t("Name"), |text| {
        let name = text.trim();
        // The name that mou gave stays as it is, so that it follows the language.
        let name = if name == t("All mice") { "All mice" } else { name }.to_string();
        edit_rule(|r| r.name = name);
    });

    let start_over = Switch::new(t("Ignore the rules above"), |on| edit_rule(|r| r.start_over = on));

    // The entries change with the connected devices, so each popup remembers what its entries mean.
    let devices: Rc<RefCell<Vec<DeviceMatch>>> = Rc::default();
    let d = devices.clone();
    let device = Popup::new(t("Device"), &[t("Any device")], move |i| {
        let m = d.borrow().get(i).cloned();
        if let Some(m) = m {
            edit_rule(|r| r.when.device = m);
        }
    });
    let port = Switch::new(t("Only at this USB port"), |on| {
        with(|a| {
            let location = a.config().rules.get(a.interface.selected()).and_then(|r| {
                let m = DeviceMatch { port: None, ..r.when.device.clone() };
                a.mice().iter().find(|x| m.matches(&x.info)).and_then(|x| x.info.location)
            });
            edit_rule(|r| r.when.device.port = location.filter(|_| on).and_then(|l| u32::try_from(l).ok()));
            a.refresh();
        });
    });

    let profile_names: Rc<RefCell<Vec<Option<String>>>> = Rc::default();
    let p = profile_names.clone();
    let profile = Popup::new(t("Profile"), &[t("Any profile")], move |i| {
        let n = p.borrow().get(i).cloned().flatten();
        edit_rule(|r| r.when.profile = n);
    });

    let (apps, apps_row) = apps_field(
        t("Apps"),
        t("In every app"),
        |list| edit_rule(|r| r.when.app = list),
        |id| {
            edit_rule(|r| {
                if !r.when.app.contains(&id) {
                    r.when.app.push(id);
                }
            });
        },
    );
    let same = |n: &str| n.to_string();
    let known = || with(scope::displays).unwrap_or_default();
    let displays =
        Tokens::new(t("Displays"), t("On every display"), FORM - 8.0 - ADD, same, same, known, |list| {
            edit_rule(|r| r.when.display = list)
        });
    let add_display = MenuButton::new(t("Add a display"), move || {
        let items = known().into_iter().map(|name| {
            Item::action(name.clone(), move || {
                edit_rule(|r| {
                    if !r.when.display.contains(&name) {
                        r.when.display.push(name.clone());
                    }
                });
            })
        });
        items.collect()
    });
    add_display.set_title(t("Add…"));

    let port_row = line(t("Only at this USB port"), t("Tells two identical mice apart."), Some(port.view()));
    let form = card(vec![
        line(t("Use this rule"), "", Some(enabled.view())),
        line(t("Name"), "", Some(name.view().width(FORM))),
        line(t("Device"), "", Some(device.view().width(FORM))),
        port_row.clone(),
        line(t("Profile"), "", Some(profile.view().width(FORM))),
        line(
            t("Apps"),
            t("Also by ID or path. A * at the end covers a group: com.example.*"),
            Some(apps_row),
        ),
        line(
            t("Displays"),
            "",
            Some(row(8.0, Align::Center, vec![displays.view(), add_display.view().width(ADD)])),
        ),
        line(
            t("Ignore the rules above"),
            t("If nothing else is set in this rule, mou is off here."),
            Some(start_over.view()),
        ),
    ]);
    b.on_update(move |cx| {
        let r = &cx.own;
        enabled.set(r.enabled);
        start_over.set(r.start_over);
        name.set(if r.name == "All mice" { t("All mice") } else { &r.name });
        apps.set(&r.when.app);
        displays.set(&r.when.display);

        let (titles, list, at) = device_choices(cx, &r.when.device);
        device.set_items(&titles);
        devices.replace(list);
        device.select(at);
        port.set(r.when.device.port.is_some());
        port_row.set_hidden(r.when.device.name.is_none());

        let mut names = vec![None];
        names.extend(cx.config.profiles.iter().map(|p| Some(p.name.clone())));
        if r.when.profile.is_some() && !names.contains(&r.when.profile) {
            names.push(r.when.profile.clone());
        }
        let titles: Vec<String> =
            names.iter().map(|n| n.clone().unwrap_or_else(|| t("Any profile").into())).collect();
        profile.set_items(&titles);
        profile.select(names.iter().position(|n| *n == r.when.profile).unwrap_or(0));
        profile_names.replace(names);
    });
    form
}

/// Titles, meanings, and the current position of the device popup.
fn device_choices(cx: &Cx<'_>, now: &DeviceMatch) -> (Vec<String>, Vec<DeviceMatch>, usize) {
    let kind = |k| DeviceMatch { kind: Some(k), ..Default::default() };
    let mut list = vec![DeviceMatch::default(), kind(DeviceKind::Mouse), kind(DeviceKind::Trackpad)];
    let mut titles: Vec<String> =
        [t("Any device, also the trackpad"), t("All mice"), t("All trackpads")].map(String::from).into();
    for m in cx.app.mice() {
        let d = DeviceMatch::exactly(&m.info);
        if !list.contains(&d) {
            titles.push(format!("{} ({:04x}:{:04x})", m.info.name, m.info.vendor, m.info.product));
            list.push(d);
        }
    }
    let plain = DeviceMatch { port: None, ..now.clone() };
    let at = list.iter().position(|d| *d == plain).unwrap_or_else(|| {
        titles.push(tf!("{} (not connected)", device_title(&plain)));
        list.push(plain.clone());
        list.len() - 1
    });
    // Choosing the current entry again must not lose the port.
    list[at] = now.clone();
    (titles, list, at)
}

/// Changes a profile's name everywhere it is used.
fn rename(c: &mut Config, old: &str, new: &str) {
    for p in c.profiles.iter_mut().filter(|p| p.name == old) {
        p.name = new.into();
    }
    for r in &mut c.rules {
        if r.when.profile.as_deref() == Some(old) {
            r.when.profile = Some(new.into());
        }
        for m in r.buttons.map.iter_mut().flat_map(|m| &mut m.0) {
            let actions = [
                &mut m.press,
                &mut m.click,
                &mut m.double,
                &mut m.long,
                &mut m.swipe_up,
                &mut m.swipe_down,
                &mut m.swipe_left,
                &mut m.swipe_right,
                &mut m.action,
            ];
            for a in actions.into_iter().flatten() {
                if matches!(a, Action::Profile(p) if **p == *old) {
                    *a = Action::Profile(new.into());
                }
            }
        }
    }
}

fn free_name(c: &Config, wish: &str) -> String {
    let taken = |n: &str| c.profiles.iter().any(|p| p.name == n);
    if !taken(wish) {
        return wish.into();
    }
    (2..).map(|i| format!("{wish} {i}")).find(|n| !taken(n)).unwrap_or_default()
}

fn profiles(b: &Builder) -> View {
    let chosen: Rc<Cell<usize>> = Rc::default();
    let edit = {
        let chosen = chosen.clone();
        move |f: &dyn Fn(&mut Profile)| {
            let i = chosen.get();
            with(|a| {
                a.edit(|c| {
                    if let Some(p) = c.profiles.get_mut(i) {
                        f(p);
                    }
                });
            });
        }
    };
    let c = chosen.clone();
    let table = List::new(t("Profiles"), true, 5, move |i| {
        if let Some(i) = i {
            c.set(i);
            with(App::refresh);
        }
    });
    let c = chosen.clone();
    let new_profile = move || {
        with(|a| {
            a.edit(|c| c.profiles.push(Profile { name: free_name(c, t("Profile")), ..Default::default() }));
            c.set(a.config().profiles.len().saturating_sub(1));
            a.refresh();
        });
    };
    let add = Button::symbol("plus", t("Add a profile"), new_profile.clone());
    let c = chosen.clone();
    let take_out = move || {
        let i = c.get();
        with(|a| {
            a.edit(|c| {
                if i < c.profiles.len() {
                    c.profiles.remove(i);
                }
            });
        });
    };
    let remove = Button::symbol("minus", t("Remove the profile"), take_out.clone());
    table.on_delete(move |_| take_out());
    let c = chosen.clone();
    let name = TextField::new(t("Name of the profile"), t("Name"), move |text| {
        let (new, i) = (text.trim().to_string(), c.get());
        with(|a| {
            let old = a.config().profiles.get(i).map(|p| p.name.clone());
            let free = !a.config().profiles.iter().any(|p| p.name == new);
            if let Some(old) = old.filter(|_| !new.is_empty() && free) {
                let by_hand = a.state.borrow().content().profile.as_ref() == Some(&old);
                a.edit(|c| rename(c, &old, &new));
                if by_hand {
                    a.set_profile(Some(new.clone()));
                }
            }
            a.refresh();
        });
    });
    let e = edit.clone();
    let e2 = edit.clone();
    let (apps, apps_row) = apps_field(
        t("Apps that turn the profile on"),
        t("No app"),
        move |list| e(&|p| p.apps.clone_from(&list)),
        move |id| {
            e2(&|p| {
                if !p.apps.contains(&id) {
                    p.apps.push(id.clone());
                }
            });
        },
    );
    let e = edit.clone();
    let shortcut = Recorder::new(t("Shortcut of the profile"), move |k| {
        if let Err(why) = k.as_hotkey() {
            ui::alert(t("This shortcut does not work"), &why, &[t("OK")], false, None);
            with(App::refresh);
            return;
        }
        e(&|p| p.shortcut = Some(k.clone()));
    });
    let e = edit;
    let clear = Button::symbol("xmark", t("Remove the shortcut"), move || e(&|p| p.shortcut = None));
    let details = [
        line(t("Name"), "", Some(name.view().width(FORM))),
        line(
            t("Turns on with"),
            t("The profile is active while one of these apps is in front."),
            Some(apps_row),
        ),
        line(t("Shortcut"), "", Some(row(8.0, Align::Center, vec![shortcut.view(), clear.view()]))),
    ];
    let add_first = Button::new(t("Add a Profile"), new_profile);
    let empty = line(t("No profiles"), t("Most people do not need one."), Some(add_first.view()));
    let (list, all, none) = (table.clone(), details.clone(), empty.clone());
    let foot = padded(row(6.0, Align::Center, vec![add.into(), remove.into(), spacer()]), 10.0, 8.0);
    let bar = foot.clone();
    b.on_update(move |cx| {
        let profiles = &cx.config.profiles;
        chosen.set(chosen.get().min(profiles.len().saturating_sub(1)));
        let active = cx.app.profile();
        let manual = cx.app.state.borrow().content().profile.is_some();
        let shown = profiles.iter().map(|p| {
            let on = active.as_deref() == Some(p.name.as_str());
            Row {
                symbol: if on { "checkmark.circle" } else { "circle.dashed" },
                sign: Sign::State,
                title: p.name.clone(),
                note: match (on, manual) {
                    (true, true) => t("Active, chosen by hand").into(),
                    (true, false) => t("Active, turned on by an app").into(),
                    (false, _) if p.apps.is_empty() => t("Not active").into(),
                    (false, _) => {
                        tf!(
                            "Turns on with {}",
                            p.apps.iter().map(|a| app_name(a)).collect::<Vec<_>>().join(", ")
                        )
                    }
                },
                extra: p.shortcut.as_ref().map(ui::pretty).unwrap_or_default(),
                ..Default::default()
            }
        });
        list.set(shown.collect(), Some(chosen.get()));
        list.view().set_hidden(profiles.is_empty());
        none.set_hidden(!profiles.is_empty());
        all.iter().for_each(|r| r.set_hidden(profiles.is_empty()));
        bar.set_hidden(profiles.is_empty());
        if let Some(p) = profiles.get(chosen.get()) {
            name.set(&p.name);
            apps.set(&p.apps);
            shortcut.set(p.shortcut.as_ref());
            clear.view().set_hidden(p.shortcut.is_none());
        }
    });
    let mut rows = vec![sections(0.0, vec![empty, table.view()]), foot];
    rows.extend(details);
    card(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mou_core::config::{parse, render};

    #[test]
    fn renaming_a_profile_keeps_everything_connected() {
        let mut c = parse(
            "version = 1\n[[profile]]\nname = \"Work\"\n[[rule]]\nwhen.profile = \"Work\"\nbuttons.map = [{ trigger = \"back\", click = \"profile Work\", double = \"profile Work\" }]\n",
        )
        .unwrap();
        rename(&mut c, "Work", "Office");
        let text = render(&c);
        assert!(!text.contains("Work"), "{text}");
        assert_eq!(text.matches("Office").count(), 4);
        assert_eq!(free_name(&c, "Office"), "Office 2");
    }

    #[test]
    fn conditions_are_described() {
        let c = parse(
            "version = 1\n[[rule]]\nwhen = { app = \"com.a\", device = { kind = \"mouse\" } }\n[[rule]]\n",
        )
        .unwrap();
        assert_eq!(describe(&c.rules[0].when), "all mice, in com.a");
        assert_eq!(describe(&c.rules[1].when), "always, also for the trackpad");
    }
}
