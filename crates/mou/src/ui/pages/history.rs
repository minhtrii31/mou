//! Earlier versions of the settings.

use crate::app::{App, with};
use crate::ui::bind::{Builder, rule_title};
use crate::ui::undo::restore;
use crate::ui::window::Page;
use mou_core::config::{Rule, parse};
use mou_core::text::t;
use mou_core::tf;
use mou_store::config::{Version, summary};
use mou_sys::ui::{
    Align, Button, Ink, List, Row, Segments, Sign, TextArea, card, empty, padded, row, section, sections,
    spacer,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A version, the symbol of the page where it changed something, and what it changed in a few words.
struct Entry {
    version: Version,
    symbol: &'static str,
    change: String,
}

type Versions = Rc<RefCell<Vec<Entry>>>;

fn read(a: &App) -> Vec<Entry> {
    let s = a.store.borrow();
    let versions = s.versions();
    let texts: Vec<String> = versions.iter().map(|v| s.version_text(v).unwrap_or_default()).collect();
    versions
        .into_iter()
        .enumerate()
        .map(|(i, version)| {
            let (symbol, change) = texts
                .get(i + 1)
                .map_or_else(|| ("flag", t("First version").into()), |old| told(old, &texts[i]));
            Entry { version, symbol, change }
        })
        .collect()
}

const MIXED: &str = "slider.horizontal.3";

/// What is different, in the words of the pages and not of the file. The symbol is that of the page.
fn told(old: &str, new: &str) -> (&'static str, String) {
    // Somebody can write anything into the file.
    let (Ok(old_config), Ok(new_config)) = (parse(old), parse(new)) else {
        return (MIXED, summary(old, new));
    };
    let mut all = rules(&old_config.rules, &new_config.rules);
    if old_config.profiles != new_config.profiles {
        all.push(("person.crop.circle", t("Profiles").into()));
    }
    if old_config.general != new_config.general {
        all.push(("gearshape", t("Settings of the app").into()));
    }
    match all.as_slice() {
        [] => ("text.alignleft", t("Order or comments").into()),
        [one] => one.clone(),
        [one, rest @ ..] => (MIXED, tf!("{} (and {} more)", one.1, rest.len())),
    }
}

fn rules(old: &[Rule], new: &[Rule]) -> Vec<(&'static str, String)> {
    const RULES: &str = "square.3.layers.3d";
    if old == new {
        return vec![];
    }
    let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let name = |list: &[Rule]| list.get(same).map(|r| rule_title(same, r)).unwrap_or_default();
    if new.len() > old.len() {
        return vec![(RULES, tf!("New rule: {}", name(new)))];
    }
    if new.len() < old.len() {
        return vec![(RULES, tf!("Removed rule: {}", name(old)))];
    }
    if old.iter().all(|r| new.contains(r)) {
        return vec![(RULES, t("Order of the rules").into())];
    }
    let mut out = Vec::new();
    for (i, (a, b)) in old.iter().zip(new).enumerate().filter(|(_, (a, b))| a != b) {
        let parts: Vec<(&'static str, &'static str)> = [
            (a.scroll != b.scroll, "arrow.up.and.down.circle", t("Scrolling")),
            (a.pointer != b.pointer, "cursorarrow.motionlines", t("Pointer")),
            (a.buttons != b.buttons, "computermouse", t("Buttons")),
            (a.hardware != b.hardware, "externaldrive", t("Stored in the device")),
            (a.when != b.when || a.start_over != b.start_over, RULES, t("Where the rule applies")),
            (a.enabled != b.enabled, RULES, if b.enabled { t("Switched on") } else { t("Switched off") }),
            (a.name != b.name, RULES, t("Name")),
        ]
        .into_iter()
        .filter_map(|(changed, symbol, title)| changed.then_some((symbol, title)))
        .collect();
        let symbol = if let [one] = parts.as_slice() { one.0 } else { MIXED };
        let titles: Vec<&str> = parts.iter().map(|p| p.1).collect();
        // The state is said already.
        let title = rule_title(i, &Rule { enabled: true, ..b.clone() });
        out.push((symbol, format!("{}  ·  {title}", titles.join(", "))));
    }
    out
}

/// What a version changed: the lines that are gone with a minus, the new ones with a plus, and where they are.
fn changes(old: &str, new: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    // The length of the longest common part from each pair of lines to the end.
    let mut common = vec![vec![0_u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i][j] =
                if a[i] == b[j] { common[i + 1][j + 1] + 1 } else { common[i + 1][j].max(common[i][j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out: Vec<String> = Vec::new();
    // The table that a changed line belongs to says more than its number.
    let (mut place, mut said) = ("", "");
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            if a[i].starts_with('[') {
                (place, said) = (a[i], "");
            }
            (i, j) = (i + 1, j + 1);
            continue;
        }
        let new_one = i == a.len() || (j < b.len() && common[i][j + 1] > common[i + 1][j]);
        let line = if new_one { b[j] } else { a[i] };
        if new_one {
            j += 1
        } else {
            i += 1
        }
        if line.trim().is_empty() {
            continue;
        }
        if said != place {
            out.push(format!("  {place}"));
            said = place;
        }
        out.push(format!("{} {line}", if new_one { '+' } else { '−' }));
    }
    out.join("\n")
}

pub fn page() -> Page {
    let b = Builder::default();
    let list: Versions = Rc::default();
    let chosen: Rc<Cell<usize>> = Rc::default();
    let preview = TextArea::new(t("Content of the chosen version"));

    let whole = Rc::new(Cell::new(false));
    let show = {
        let (list, preview, whole) = (list.clone(), preview.clone(), whole.clone());
        move |i: usize| {
            let text = |i: usize| {
                list.borrow()
                    .get(i)
                    .and_then(|e| with(|a| a.store.borrow().version_text(&e.version)).flatten())
            };
            let new = text(i).unwrap_or_default();
            preview.set_colored(
                &match text(i + 1).filter(|_| !whole.get()) {
                    Some(old) => changes(&old, &new),
                    None => new,
                },
                |line| match line.chars().next() {
                    Some('+') if !whole.get() => Ink::Accent,
                    Some('−' | ' ') if !whole.get() => Ink::Secondary,
                    _ => Ink::Text,
                },
            );
        }
    };
    let (w, s, c) = (whole, show.clone(), chosen.clone());
    let kind = Segments::new(t("Show"), &[t("Changes"), t("Whole File")], move |i| {
        w.set(i == 1);
        s(c.get());
    });
    let (c, s) = (chosen.clone(), show.clone());
    let table = List::new(t("Versions, newest first"), false, 7, move |i| {
        c.set(i.unwrap_or(0));
        s(c.get());
    });
    let (l, c) = (list.clone(), chosen.clone());
    let use_it = Button::new(t("Go Back to This Version"), move || {
        let v = l.borrow().get(c.get()).map(|e| e.version.clone());
        if let Some(v) = v {
            c.set(0);
            with(|a| {
                a.save_now();
                restore(a, &v);
            });
        }
    });
    let (table2, go) = (table.clone(), use_it.clone());
    b.on_update(move |cx| {
        let now = cx.app.store.borrow().versions();
        if !now.iter().eq(list.borrow().iter().map(|e| &e.version)) {
            list.replace(read(cx.app));
        }
        chosen.set(chosen.get().min(now.len().saturating_sub(1)));
        // `2026-12-27 18.30.05.123` becomes “Today at 18:30”.
        let time = |n: &str| {
            let stamp = n.get(..19).unwrap_or(n);
            mou_sys::time::friendly(stamp, "yyyy-MM-dd HH.mm.ss").unwrap_or_else(|| n.to_string())
        };
        let versions = list.borrow();
        let rows = versions.iter().enumerate().map(|(i, e)| {
            let when = time(&e.version.name);
            Row {
                symbol: e.symbol,
                sign: if i == 0 { Sign::Subject } else { Sign::State },
                title: e.change.clone(),
                extra: if i == 0 { format!("{}  ·  {when}", t("In use")) } else { when },
                ..Default::default()
            }
        });
        let rows = rows.collect();
        drop(versions);
        table2.set(rows, Some(chosen.get()));
        go.set_enabled(chosen.get() > 0);
        show(chosen.get());
    });
    let none = card(vec![empty(
        "clock.arrow.circlepath",
        t("No earlier versions yet"),
        t("mou keeps one as soon as you change something."),
        vec![],
    )]);
    let foot = row(8.0, Align::Center, vec![kind.view(), spacer(), use_it.into()]);
    let all = sections(
        26.0,
        vec![
            section(
                "",
                t("Every change is kept. Going back is a change as well, so nothing is lost."),
                card(vec![table.view()]),
            ),
            section(
                t("The chosen version"),
                "",
                card(vec![padded(preview.view().height(170.0), 6.0, 6.0), padded(foot, 14.0, 9.0)]),
            ),
        ],
    );
    let (n, a) = (none.clone(), all.clone());
    b.on_update(move |cx| {
        let nothing = cx.app.store.borrow().versions().is_empty();
        n.set_hidden(!nothing);
        a.set_hidden(nothing);
    });
    let view = sections(0.0, vec![none, all]);
    Page { view, updates: b.finish() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_says_what_it_changed() {
        let of = |rules: &str| format!("version = 1\n{rules}");
        let one = "[[rule]]\nname = \"Work\"\n";
        let says = |a: &str, b: &str| told(&of(a), &of(b)).1;
        assert_eq!(says(one, &format!("{one}scroll.vertical.reverse = true")), "Scrolling  ·  Work");
        let both = format!("{one}scroll.vertical.reverse = true\npointer.speed = 0.5");
        assert_eq!(says(one, &both), "Scrolling, Pointer  ·  Work");
        assert_eq!(says(one, &format!("{one}enabled = false")), "Switched off  ·  Work");
        assert_eq!(says("", one), "New rule: Work");
        assert_eq!(says(one, ""), "Removed rule: Work");
        assert_eq!(says(one, &format!("# mine\n{one}")), "Order or comments");
        assert!(!says(one, "oops = = 1").is_empty(), "a mistake in the file is no reason to say nothing");
    }

    #[test]
    fn changes_show_what_is_new_and_what_is_gone() {
        let old = "version = 1\n\n[general]\nmenu = true\n\n[scroll]\nreverse = false\nspeed = 2";
        let new = "version = 1\n\n[general]\nmenu = true\n\n[scroll]\nreverse = true\nspeed = 2\nlines = 3";
        assert_eq!(changes(old, new), "  [scroll]\n− reverse = false\n+ reverse = true\n+ lines = 3");
        assert_eq!(changes(old, old), "");
        assert_eq!(changes("", "a = 1"), "+ a = 1");
    }
}
