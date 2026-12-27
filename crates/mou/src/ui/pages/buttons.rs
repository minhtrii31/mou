//! Mappings and everything else about buttons.

use crate::app::{App, act, with};
use crate::ui::action::{ButtonPicker, action_title, button_title, trigger_title};
use crate::ui::art::{ButtonStage, CALLS, REACH};
use crate::ui::bind::{Builder, Cx, Field, Range, edit_rule, field, settings_from_above};
use crate::ui::mapping::Edit;
use crate::ui::window::Page;
use mou_core::action::{Action, Command};
use mou_core::config::{AutoScrollMode, BackForward, DebounceMode, Mapping, Rule};
use mou_core::ideas::IDEAS;
use mou_core::text::t;
use mou_core::tf;
use mou_core::trigger::{Input, Trigger};
use mou_core::types::Button;
use mou_sys::ui::{
    Align, Button as Push, Checkbox, Item, List, MenuButton, Row, View, card, empty, row, section,
    section_with, sections,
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

/// The same as short as possible, for a row of the list: arrows for swipes, and one word for the pair that switches
/// spaces.
fn compact(m: &Mapping) -> String {
    let is = |a: &Option<Action>, c: Command| *a == Some(Action::Command(c));
    let turns =
        |to_left: Command, to_right: Command| is(&m.swipe_left, to_left) && is(&m.swipe_right, to_right);
    let spaces =
        turns(Command::SpaceLeft, Command::SpaceRight) || turns(Command::SpaceRight, Command::SpaceLeft);
    let named = |sign: &str, a: &Option<Action>| {
        a.as_ref()
            .map(|a| if sign.is_empty() { action_title(a) } else { format!("{sign} {}", action_title(a)) })
    };
    let parts = [
        named("", &m.click),
        named("", &m.press),
        named("", &m.action),
        named(&format!("{}:", t("Double press")), &m.double),
        named(&format!("{}:", t("Long press")), &m.long),
        m.drag.map(|_| format!("↕↔ {}", t("Spaces"))),
        named("↑", &m.swipe_up),
        named("↓", &m.swipe_down),
        spaces.then(|| format!("↔ {}", t("Spaces"))),
        named("←", &m.swipe_left).filter(|_| !spaces),
        named("→", &m.swipe_right).filter(|_| !spaces),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join("   ")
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
            section(t("Fine-tuning"), "", card([timing(&b), debounce(&b)].concat())),
        ],
    );
    b.edits(view.clone());
    Page { view, updates: b.finish() }
}

/// The mappings of the chosen rule, and after them those it gets from the rules above, each with the name of its rule.
fn list(cx: &Cx<'_>) -> Vec<(Mapping, Option<String>)> {
    let of = |r: &Rule| r.buttons.map.clone().unwrap_or_default().0;
    let own = of(&cx.own);
    let above = of(&cx.above.settings).into_iter().filter(|m| own.iter().all(|o| o.trigger != m.trigger));
    let above: Vec<_> = above
        .map(|m| {
            let from = cx.origin(|r| of(r).iter().any(|x| x.trigger == m.trigger));
            (m, Some(from.unwrap_or_default()))
        })
        .collect();
    own.into_iter().map(|m| (m, None)).chain(above).collect()
}

/// Opens the editor. A mapping of a rule above becomes one of this rule when it is saved.
fn edit(list: &Listed, i: usize) {
    let what = match list.borrow().get(i) {
        Some((_, None)) => Edit::Existing(i),
        Some((m, Some(_))) => Edit::Copy(Box::new(m.clone())),
        None => return,
    };
    act(|a| a.interface.edit_mapping(a, &what));
}

type Listed = Rc<RefCell<Vec<(Mapping, Option<String>)>>>;

/// The mapping of a button alone, without modifier keys or other buttons.
fn of_button(list: &[(Mapping, Option<String>)], b: Button) -> Option<usize> {
    list.iter().position(|(m, _)| m.trigger == Trigger::button(b))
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
    let now: Listed = Rc::default();
    let lit: Rc<RefCell<Vec<Button>>> = Rc::default();
    let l = lit.clone();
    let stage = ButtonStage::new(move |x| l.borrow().contains(&x));
    let mut calls = Vec::new();
    for (x, y, right) in CALLS {
        let n = now.clone();
        let call = Push::new("", move || {
            let known = of_button(&n.borrow(), x);
            match known {
                Some(i) => edit(&n, i),
                None => act(|a| a.interface.edit_mapping(a, &Edit::New(Trigger::button(x)))),
            }
        });
        let side = if right { 1.0 } else { -1.0 };
        let v = call.view().max_width(154.0);
        stage.canvas().place(&v, 0.5, side * REACH, y, if right { 0.0 } else { 1.0 });
        calls.push((x, call));
    }
    let canvas = stage.canvas().clone();
    let c = canvas.clone();
    b.on_update(move |cx| {
        let maps = list(cx);
        let mut used = Vec::new();
        for (x, call) in &calls {
            let mapping = of_button(&maps, *x).map(|i| &maps[i].0);
            let own = built_in(*x, &cx.all);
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
    card(vec![canvas.view()])
}

/// Takes a mapping out of the chosen rule. One of a rule above is not in this rule, so its position is behind the end.
fn take_out(i: usize) {
    edit_rule(|r| {
        let map = &mut r.buttons.map.get_or_insert_default().0;
        if i < map.len() {
            map.remove(i);
        }
    });
}

fn mappings(b: &Builder) -> View {
    let shown: Listed = Rc::default();
    let table = List::new(t("Mappings"), false, 8, |_| {});
    let s = shown.clone();
    table.on_click(move |i| edit(&s, i));
    table.on_delete(take_out);
    let s = shown.clone();
    table.on_menu(move |i| {
        let own = s.borrow().get(i).is_some_and(|m| m.1.is_none());
        let s = s.clone();
        vec![
            Item::action(t("Edit…"), move || edit(&s, i)),
            Item::action(t("Remove"), move || take_out(i)).enabled(own),
        ]
    });
    let empty = empty(
        "computermouse",
        t("No mappings yet"),
        t(
            "Click a button in the picture, or start with a ready-made idea. Swipes, combinations, and a held button plus the wheel work as well.",
        ),
        vec![add_button().view(), ideas().view()],
    );
    let add = Push::symbol("plus", t("Add a mapping"), || {
        act(|a| a.interface.edit_mapping(a, &Edit::New(Trigger::button(Button::BACK))));
    });
    let tools = vec![ideas().view(), add.view()];
    let (rows_of, none, above) = (table.clone(), empty.clone(), tools.clone());
    b.on_update(move |cx| {
        let maps = list(cx);
        let rows: Vec<Row> = maps
            .iter()
            .map(|(m, from)| {
                let from = from.as_ref().map(|f| tf!("From “{}”", f));
                let title = trigger_title(&m.trigger);
                let full = [Some(format!("{title}: {}", describe(m))), from.clone()];
                Row {
                    symbol: match (&m.trigger.input, m.trigger.hold.is_empty()) {
                        (Input::Wheel(_), _) => "arrow.up.and.down.circle",
                        (_, false) => "hand.tap",
                        _ => "computermouse",
                    },
                    title,
                    extra: compact(m),
                    wide_extra: true,
                    full: full.into_iter().flatten().collect::<Vec<_>>().join("\n"),
                    opens: true,
                    dim: from.is_some(),
                    ..Default::default()
                }
            })
            .collect();
        none.set_hidden(!rows.is_empty());
        rows_of.view().set_hidden(rows.is_empty());
        // Without mappings, the empty state has the same buttons.
        above.iter().for_each(|v| v.set_hidden(rows.is_empty()));
        let selected = rows_of.selected();
        rows_of.set(rows, selected);
        shown.replace(maps);
    });
    section_with(t("Mappings"), "", tools, card(vec![sections(0.0, vec![empty, table.view()])]))
}

fn add_button() -> Push {
    Push::new(t("Add a Mapping…"), || {
        act(|a| a.interface.edit_mapping(a, &Edit::New(Trigger::button(Button::BACK))));
    })
}

/// Ready-made mappings, with a check mark at those in use.
fn ideas() -> MenuButton {
    let b = MenuButton::new(t("Ideas"), || {
        let now = with(|a| a.config().rules.get(a.interface.selected()).cloned())
            .flatten()
            .and_then(|r| r.buttons.map)
            .unwrap_or_default();
        let mut items = Vec::new();
        let mut group = "";
        for i in IDEAS {
            if i.group != group {
                group = i.group;
                items.push(Item::Header(t(group).into()));
            }
            let used = i.is_used(&now);
            items.push(Item::choice(t(i.title), used, move || {
                edit_rule(|r| {
                    let map = r.buttons.map.get_or_insert_default();
                    if used { i.remove_from(map) } else { i.add_to(map) }
                });
            }));
        }
        items
    });
    b.set_title(t("Ideas"));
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
    ])
}

/// When a press is long, double, or a swipe. The usual values suit most hands.
fn timing(b: &Builder) -> Vec<View> {
    let rows = vec![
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
    ];
    b.fold(
        t("Timing of presses and swipes"),
        "",
        |r| {
            let l = &r.buttons;
            l.long_press_ms.is_some()
                || l.double_press_ms.is_some()
                || l.swipe_distance.is_some()
                || l.swipe_locks_pointer.is_some()
        },
        rows,
    )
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
    let trigger = b.setting(t("auto|Button"), "", vec![picker.view()], &f);
    b.on_update(move |cx| {
        picker.set(&cx.get(&f).unwrap_or_else(|| Trigger::button(Button::MIDDLE)));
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
        let off = cx.get(&on) != Some(true);
        d.iter().for_each(|r| r.set_hidden(off));
    });
    rows.extend(details);
    card(rows)
}

fn debounce(b: &Builder) -> Vec<View> {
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
                    let now = with(|a| {
                        let mut all = settings_from_above(a);
                        all.add_settings(a.config().rules.get(a.interface.selected())?);
                        f.get(&all)
                    });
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
    let which = b.setting(
        t("For these buttons"),
        "",
        vec![row(10.0, Align::Center, boxes.iter().map(|c| c.1.view()).collect())],
        &f,
    );
    b.on_update(move |cx| {
        let list = cx.get(&f).unwrap_or_default();
        for (x, c) in &boxes {
            c.set(list.is_empty() || list.contains(x));
        }
    });
    b.fold(
        t("My mouse double-clicks by itself"),
        t("Old switches bounce: one click arrives as two, or a drag breaks off."),
        |r| r.buttons.debounce_ms.is_some_and(|ms| ms > 0),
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
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swipes_between_spaces_are_one_thing() {
        let mut m = Mapping::new(Trigger::button(Button::MIDDLE));
        let of = |c| Some(Action::Command(c));
        (m.swipe_up, m.swipe_left, m.swipe_right) =
            (of(Command::MissionControl), of(Command::SpaceRight), of(Command::SpaceLeft));
        assert_eq!(compact(&m), "↑ Mission Control   ↔ Spaces");
        m.swipe_right = None;
        assert_eq!(compact(&m), "↑ Mission Control   ← Move right a space");
    }
}
