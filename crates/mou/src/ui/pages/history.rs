//! Earlier versions of the settings.

use crate::app::{App, with};
use crate::ui::bind::Builder;
use crate::ui::settings::Page;
use mou_core::text::t;
use mou_store::config::{Version, summary};
use mou_sys::ui::{self, Align, Button, List, Row, TextArea, card, padded, row, section, sections, spacer};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Versions with a text that says what changed.
type Versions = Rc<RefCell<Vec<(Version, String)>>>;

pub fn restore(a: &App, v: &Version) {
    let r = a.store.borrow_mut().restore(v);
    match r {
        Ok(()) => a.settings_replaced(),
        Err(e) => {
            ui::alert(t("This version cannot be used"), &e, &[t("OK")], false, None);
        }
    }
}

/// Goes back to the settings from before the last change.
pub fn undo(a: &App) {
    a.save_now();
    let versions = a.store.borrow().versions();
    // With a broken file, the newest version is the one from before the mistake.
    let i = usize::from(a.store.borrow().error().is_none());
    if let Some(v) = versions.get(i) {
        restore(a, v);
    }
}

fn read(a: &App) -> Vec<(Version, String)> {
    let s = a.store.borrow();
    let versions = s.versions();
    let texts: Vec<String> = versions.iter().map(|v| s.version_text(v).unwrap_or_default()).collect();
    versions
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            let change =
                texts.get(i + 1).map_or_else(|| t("First version").into(), |old| summary(old, &texts[i]));
            (v, change)
        })
        .collect()
}

pub fn page() -> Page {
    let b = Builder::default();
    let list: Versions = Rc::default();
    let chosen: Rc<Cell<usize>> = Rc::default();
    let preview = TextArea::new(t("Content of the chosen version"));

    let show = {
        let (list, preview) = (list.clone(), preview.clone());
        move |i: usize| {
            let text =
                list.borrow().get(i).and_then(|v| with(|a| a.store.borrow().version_text(&v.0)).flatten());
            preview.set(&text.unwrap_or_default(), false);
        }
    };
    let (c, s) = (chosen.clone(), show.clone());
    let table = List::new(t("Versions, newest first"), true, 6, move |i| {
        c.set(i.unwrap_or(0));
        s(c.get());
    });
    let (l, c) = (list.clone(), chosen.clone());
    let use_it = Button::new(t("Go Back to This Version"), move || {
        let v = l.borrow().get(c.get()).map(|v| v.0.clone());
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
        if !now.iter().eq(list.borrow().iter().map(|v| &v.0)) {
            list.replace(read(cx.app));
        }
        chosen.set(chosen.get().min(now.len().saturating_sub(1)));
        // `2026-12-27 18.30.05.123` becomes “Today at 18:30”.
        let time = |n: &str| {
            let stamp = n.get(..19).unwrap_or(n);
            mou_sys::time::friendly(stamp, "yyyy-MM-dd HH.mm.ss").unwrap_or_else(|| n.to_string())
        };
        let versions = list.borrow();
        let rows = versions.iter().enumerate().map(|(i, (v, change))| Row {
            symbol: if i == 0 { "checkmark.circle.fill" } else { "clock" },
            title: time(&v.name),
            note: change.clone(),
            extra: if i == 0 { t("In use").into() } else { String::new() },
            ..Default::default()
        });
        let rows = rows.collect();
        drop(versions);
        table2.set(rows, Some(chosen.get()));
        go.set_enabled(chosen.get() > 0);
        show(chosen.get());
    });
    let foot = padded(row(8.0, Align::Center, vec![spacer(), use_it.into()]), 10.0, 8.0);
    let view = sections(
        26.0,
        vec![
            section(
                "",
                t(
                    "mou keeps a copy of every change, also of those you make in a text editor. Going back is a change as well, so nothing is lost.",
                ),
                card(vec![table.view(), foot]),
            ),
            section(t("Content"), "", card(vec![padded(preview.view().height(230.0), 6.0, 6.0)])),
        ],
    );
    Page { view, updates: b.finish() }
}
