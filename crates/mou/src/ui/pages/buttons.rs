//! Mappings and everything else about buttons.

use crate::app::{App, act, with};
use crate::ui::action::{ButtonPicker, action_title, button_title, trigger_title};
use crate::ui::art::{ButtonStage, CALLS, REACH};
use crate::ui::bind::{Builder, Cx, Field, Range, edit_rule, field, fold};
use crate::ui::mapping::Edit;
use crate::ui::settings::Page;
use mou_core::config::{AutoScrollMode, BackForward, DebounceMode, Mapping, Rule};
use mou_core::ideas::IDEAS;
use mou_core::text::t;
use mou_core::tf;
use mou_core::trigger::{Input, Trigger};
use mou_core::types::Button;
use mou_sys::ui::{
    Align, Button as Push, Checkbox, Item, List, Row, View, card, line, open_menu, padded, row, section,
    sections, spacer,
};
use std::cell::RefCell;
use std::rc::Rc;

/// All gestures of a mapping in one line.
fn describe(m: &Mapping) -> String {
    let named = |name: &'static str, a: &Option<_>| {
        a.as_ref().map(|a| {
            let a = action_title(a);
            if name.is_empty() { a } else { format!("{name}: {a}") }
        })
    };
    let parts = [
        named("", &m.click),
        named(t("Double press"), &m.double),
        named(t("Long press"), &m.long),
        m.drag.map(|_| t("Move: Spaces and Mission Control").into()),
        named(t("Swipe up"), &m.swipe_up),
        named(t("Swipe down"), &m.swipe_down),
        named(t("Swipe left"), &m.swipe_left),
        named(t("Swipe right"), &m.swipe_right),
        named(if m.repeat { t("Repeats") } else { t("At once") }, &m.press),
        named("", &m.action),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
}

/// The most important gesture, and how many more there are.
fn brief(m: &Mapping) -> String {
    let all: Vec<String> =
        [&m.click, &m.press, &m.double, &m.long, &m.swipe_up, &m.swipe_down, &m.swipe_left, &m.swipe_right]
            .into_iter()
            .flatten()
            .map(action_title)
            .chain(m.drag.map(|_| t("Spaces").into()))
            .collect();
    match all.split_first() {
        Some((first, [])) => first.clone(),
        Some((first, more)) => format!("{first}  +{}", more.len()),
        None => t("As usual").into(),
    }
}

fn whole(f: Field<u32>) -> Field<f64> {
    let g = f.clone();
    Field::new(move |r| f.get(r).map(f64::from), move |r, v: Option<f64>| g.write(r, v.map(|v| v as u32)))
}

pub fn page() -> Page {
    let b = Builder::default();
    let view = sections(
        26.0,
        vec![
            stage(&b),
            mappings(&b),
            section(t("For all buttons"), "", general(&b)),
            section(
                t("Auto scroll"),
                t("Click, then move the pointer away: the farther, the faster the page scrolls."),
                auto_scroll(&b),
            ),
            section(t("Worn switches"), "", debounce(&b)),
        ],
    );
    Page { view, updates: b.finish() }
}

/// The mappings of the chosen rule.
fn list(cx: &Cx<'_>) -> Vec<Mapping> {
    cx.rule().buttons.map.unwrap_or_default().0
}

/// The mapping of a button alone, without modifier keys or other buttons.
fn of_button(list: &[Mapping], b: Button) -> Option<usize> {
    list.iter().position(|m| m.trigger == Trigger::button(b))
}

/// What a button does without a mapping, because of another setting on this page.
fn built_in(b: Button, r: &Rule) -> Option<&'static str> {
    let l = &r.buttons;
    let auto = l.auto_scroll.as_ref().filter(|a| a.enabled == Some(true));
    if auto
        .is_some_and(|a| a.trigger.clone().unwrap_or(Trigger::button(Button::MIDDLE)) == Trigger::button(b))
    {
        return Some(t("Auto scroll"));
    }
    match (b, l.back_forward?) {
        (Button::BACK, BackForward::Both | BackForward::Back) => Some(t("Go back")),
        (Button::FORWARD, BackForward::Both | BackForward::Forward) => Some(t("Go forward")),
        _ => None,
    }
}

fn stage(b: &Builder) -> View {
    let now: Rc<RefCell<Vec<Mapping>>> = Rc::default();
    let lit: Rc<RefCell<Vec<Button>>> = Rc::default();
    let l = lit.clone();
    let stage = ButtonStage::new(move |x| l.borrow().contains(&x));
    let mut calls = Vec::new();
    for (x, y, right) in CALLS {
        let n = now.clone();
        let call = Push::new("", move || {
            let what =
                of_button(&n.borrow(), x).map_or_else(|| Edit::New(Trigger::button(x)), Edit::Existing);
            act(|a| a.interface.edit_mapping(a, &what));
        })
        .glass();
        let side = if right { 1.0 } else { -1.0 };
        let v = call.view().max_width(168.0);
        stage.canvas().place(&v, 0.5, side * REACH, y, if right { 0.0 } else { 1.0 });
        calls.push((x, call));
    }
    let canvas = stage.canvas().clone();
    let c = canvas.clone();
    b.on_update(move |cx| {
        let (maps, rule) = (list(cx), cx.rule());
        let mut used = Vec::new();
        for (x, call) in &calls {
            let mapping = of_button(&maps, *x).map(|i| &maps[i]);
            let own = built_in(*x, &rule);
            if mapping.is_some() || own.is_some() {
                used.push(*x);
            }
            let does = mapping.map_or_else(|| own.unwrap_or(t("As usual")).into(), describe);
            call.set_title(&mapping.map_or_else(|| does.clone(), brief));
            call.set_name(&tf!("{}: {}", button_title(*x), does));
        }
        now.replace(maps);
        lit.replace(used);
        c.redraw();
    });
    canvas.view()
}

fn mappings(b: &Builder) -> View {
    let table = List::new(t("Mappings"), true, 7, |_| {});
    table.on_double_click(|i| act(|a| a.interface.edit_mapping(a, &Edit::Existing(i))));
    let empty = padded(
        mou_sys::ui::Label::new(
            t("Nothing is mapped yet. Buttons, combinations, swipes, and a held button plus the wheel can do almost anything."),
            mou_sys::ui::Style::Note,
        )
        .view(),
        14.0,
        14.0,
    );
    let (t1, t2, t3, e) = (table.clone(), table.clone(), table.clone(), empty.clone());
    let edit = Push::new(t("Edit…"), move || {
        if let Some(i) = t1.selected() {
            act(|a| a.interface.edit_mapping(a, &Edit::Existing(i)));
        }
    });
    let remove = Push::symbol("minus", t("Remove the mapping"), move || {
        if let Some(i) = t2.selected() {
            edit_rule(|r| {
                let map = &mut r.buttons.map.get_or_insert_default().0;
                if i < map.len() {
                    map.remove(i);
                }
            });
        }
    });
    let add = Push::symbol("plus", t("Add a mapping"), || {
        act(|a| a.interface.edit_mapping(a, &Edit::New(Trigger::button(Button::BACK))));
    });
    let ideas = ideas();
    let foot = row(6.0, Align::Center, vec![add.view(), remove.view(), ideas.view(), spacer(), edit.view()]);
    b.on_update(move |cx| {
        let maps = list(cx);
        let rows: Vec<Row> = maps
            .iter()
            .map(|m| Row {
                symbol: match (&m.trigger.input, m.trigger.hold.is_empty()) {
                    (Input::Wheel(_), _) => "arrow.up.and.down.circle",
                    (_, false) => "hand.tap",
                    _ => "computermouse",
                },
                title: trigger_title(&m.trigger),
                note: describe(m),
                ..Default::default()
            })
            .collect();
        e.set_hidden(!rows.is_empty());
        t3.view().set_hidden(rows.is_empty());
        for b in [&edit, &remove] {
            b.set_enabled(!rows.is_empty());
        }
        let selected = t3.selected().or(Some(0));
        t3.set(rows, selected);
    });
    section(
        t("Mappings"),
        t("A mapping in a later rule replaces one for the same button here."),
        card(vec![sections(0.0, vec![empty, table.view()]), padded(foot, 10.0, 8.0)]),
    )
}

/// Ready-made mappings, with a check mark at those in use.
fn ideas() -> Push {
    let place: Rc<RefCell<Option<View>>> = Rc::default();
    let p = place.clone();
    let b = Push::new(t("Ideas"), move || {
        let now = with(|a| a.config().rules.get(a.interface.selected()).cloned())
            .flatten()
            .and_then(|r| r.buttons.map)
            .unwrap_or_default();
        let mut items = Vec::new();
        let mut group = "";
        for i in IDEAS {
            if i.group != group {
                group = i.group;
                items.push(Item::Info(t(group).into()));
            }
            let used = i.is_used(&now);
            items.push(Item::choice(t(i.title), used, move || {
                edit_rule(|r| {
                    let map = r.buttons.map.get_or_insert_default();
                    if used { i.remove_from(map) } else { i.add_to(map) }
                });
            }));
        }
        if let Some(v) = &*p.borrow() {
            open_menu(v, items);
        }
    })
    .with_symbol("lightbulb");
    place.replace(Some(b.view()));
    b
}

fn general(b: &Builder) -> View {
    let back = BackForward::ALL.iter().map(|x| (x.title(), *x)).collect();
    card(vec![
        b.toggle(t("Swap the left and right button"), "", false, &field!(buttons.swap_left_right)),
        b.choice(
            t("Back and forward as a swipe"),
            t("For apps that ignore these buttons, such as Safari. mou sends them the swipe of a trackpad."),
            back,
            BackForward::Off,
            &field!(buttons.back_forward),
        ),
        b.slider(
            t("Long press after"),
            "",
            Range::new(100.0, 3000.0, 500.0, "ms", 0),
            &whole(field!(buttons.long_press_ms)),
        ),
        b.slider(
            t("Double press within"),
            t("Only buttons with a double press wait this long before their short press."),
            Range::new(100.0, 1000.0, 250.0, "ms", 0),
            &whole(field!(buttons.double_press_ms)),
        ),
        b.slider(
            t("Swipe after"),
            t("How far you move the mouse with the button held."),
            Range::new(10.0, 400.0, 50.0, "px", 0),
            &whole(field!(buttons.swipe_distance)),
        ),
        b.toggle(
            t("Hold the pointer in place during a swipe"),
            "",
            false,
            &field!(buttons.swipe_locks_pointer),
        ),
    ])
}

fn auto_scroll(b: &Builder) -> View {
    let f: Field<Trigger> = field!(buttons.auto_scroll?.trigger);
    let g = f.clone();
    let picker = ButtonPicker::new(t("Button for auto scroll"), move |t| {
        if t.check().is_ok() {
            g.store(Some(t));
        } else {
            with(App::refresh);
        }
    });
    let trigger = line(t("auto|Button"), "", Some(picker.view()));
    b.on_update(move |cx| {
        picker.set(&f.get(&cx.rule()).unwrap_or_else(|| Trigger::button(Button::MIDDLE)));
    });
    let modes = AutoScrollMode::ALL.iter().map(|x| (x.title(), *x)).collect();
    let mut rows = vec![b.toggle(t("Use auto scroll"), "", false, &field!(buttons.auto_scroll?.enabled))];
    let details = vec![
        trigger,
        b.choice(t("auto|Works"), "", modes, AutoScrollMode::Hold, &field!(buttons.auto_scroll?.mode)),
        b.slider(t("scroll|Speed"), "", Range::factor(0.05, 20.0), &field!(buttons.auto_scroll?.speed)),
        b.toggle(t("Reverse direction"), "", false, &field!(buttons.auto_scroll?.reverse)),
        b.toggle(
            t("Links and buttons keep their normal click"),
            "",
            true,
            &field!(buttons.auto_scroll?.spare_links),
        ),
    ];
    // The details only matter when it is on.
    let (on, d): (Field<bool>, _) = (field!(buttons.auto_scroll?.enabled), details.clone());
    b.on_update(move |cx| {
        let off = on.get(&cx.rule()) != Some(true);
        d.iter().for_each(|r| r.set_hidden(off));
    });
    rows.extend(details);
    card(rows)
}

fn debounce(b: &Builder) -> View {
    let modes = DebounceMode::ALL.iter().map(|x| (x.title(), *x)).collect();
    // No list in the rule means all buttons.
    let f: Field<Vec<Button>> = field!(buttons.debounce_buttons);
    let boxes: Vec<(Button, Checkbox)> =
        [t("box|Left"), t("box|Right"), t("box|Middle"), t("box|Back"), t("box|Forward")]
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                let x = Button(i as u32);
                let f = f.clone();
                let c = Checkbox::new(name, move |on| {
                    let now = with(|a| a.config().rules.get(a.interface.selected()).and_then(|r| f.get(r)));
                    let mut list = now
                        .flatten()
                        .filter(|l| !l.is_empty())
                        .unwrap_or_else(|| (0..32).map(Button).collect());
                    list.retain(|b| *b != x);
                    if on {
                        list.push(x);
                        list.sort();
                    }
                    // Nothing chosen would mean everything, so the last box stays on.
                    let all = (0..32).all(|i| list.contains(&Button(i)));
                    f.store(if list.is_empty() {
                        Some(vec![x])
                    } else if all {
                        Some(vec![])
                    } else {
                        Some(list)
                    });
                });
                (x, c)
            })
            .collect();
    let which = line(
        t("For these buttons"),
        "",
        Some(row(10.0, Align::Center, boxes.iter().map(|c| c.1.view()).collect())),
    );
    b.on_update(move |cx| {
        let list = f.get(&cx.rule()).unwrap_or_default();
        for (x, c) in &boxes {
            c.set(list.is_empty() || list.contains(x));
        }
    });
    card(fold(
        t("My mouse double-clicks by itself"),
        t("Old switches bounce: one click arrives as two, or a drag breaks off."),
        false,
        vec![
            b.slider(
                t("Ignore clicks within"),
                t("Start with 30 ms. 0 ms is off."),
                Range::new(0.0, 500.0, 0.0, "ms", 0),
                &whole(field!(buttons.debounce_ms)),
            ),
            b.choice(t("Method"), "", modes, DebounceMode::Fast, &field!(buttons.debounce_mode)),
            which,
        ],
    ))
}
