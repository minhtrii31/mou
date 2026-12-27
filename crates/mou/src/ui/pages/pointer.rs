//! Pointer speed, focus, and movement that scrolls.

use crate::app::{App, NORMAL_SPEED, act, or_system};
use crate::ui::action::ButtonPicker;
use crate::ui::art::PointerStage;
use crate::ui::bind::{Builder, Field, Range, field};
use crate::ui::mapping::Edit;
use crate::ui::window::Page;
use mou_core::action::{Action, Command};
use mou_core::config::{Mapping, MoveScroll, OrSystem, Rule};
use mou_core::text::t;
use mou_core::tf;
use mou_core::trigger::Trigger;
use mou_core::types::Button;
use mou_sys::ui::{
    Align, Button as Push, Label, Popup, Style, View, card, line, line_from, row, section, sections,
};

/// A value that can also be left to macOS. The number is always there and shows what counts right now; changing it
/// makes it an own value.
fn or_macos(
    b: &Builder,
    title: &str,
    note: &str,
    r: Range,
    f: &Field<OrSystem>,
    set: fn(&mut Rule, Option<OrSystem>),
    now: fn(&App) -> Option<f64>,
) -> View {
    let g = f.clone();
    let value = Field::new(
        move |r| or_system(g.get(r)),
        move |rule, v: Option<f64>| set(rule, v.map(OrSystem::Value)),
    );
    let number = b.number_or(title, r, &value, now);
    // Taking the setting out of this rule is enough, unless a rule above has a number of its own.
    let g = f.clone();
    let system =
        Push::symbol("gearshape", t("As in System Settings"), move || g.store(Some(OrSystem::System)));
    let system = system.quiet().view();
    let from = Label::new("", Style::Note);
    let (s, l, g) = (system.clone(), from.clone(), f.clone());
    b.on_update(move |cx| {
        let own = or_system(cx.get(&g)).is_some();
        s.set_hidden(!own || or_system(g.get(&cx.above.settings)).is_none());
        let text = match cx.source(&g) {
            Some(rule) => tf!("From “{}”", rule),
            None if own => String::new(),
            None => t("As in System Settings").into(),
        };
        l.view().set_hidden(text.is_empty());
        l.set(&text);
    });
    line_from(title, note, &from, row(8.0, Align::Center, vec![b.reset(title, f), system, number]))
}

/// Whether a button slows the pointer down while it is held.
fn slows(r: &Rule) -> bool {
    let slow = |a: &Option<Action>| matches!(a, Some(Action::Command(Command::SlowPointer)));
    r.buttons.map.iter().flat_map(|m| &m.0).any(|m| {
        [
            &m.press,
            &m.click,
            &m.double,
            &m.long,
            &m.swipe_up,
            &m.swipe_down,
            &m.swipe_left,
            &m.swipe_right,
            &m.action,
        ]
        .into_iter()
        .any(slow)
    })
}

/// How slow the pointer gets while a button is held. Before a button does that, there is nothing to set.
fn slowed(b: &Builder) -> View {
    let f: Field<f64> = field!(pointer.slow_factor);
    let title = t("Precise pointer");
    let number = b.number(title, Range { default: 0.35, ..Range::factor(0.05, 1.0) }, &f);
    let choose = Push::new(t("Choose a Button…"), || {
        act(|a| {
            let m = Mapping {
                press: Some(Action::Command(Command::SlowPointer)),
                ..Mapping::new(Trigger::button(Button::FORWARD))
            };
            a.interface.show_window(a, Some("buttons"));
            a.interface.edit_mapping(a, &Edit::Copy(Box::new(m)));
        });
    });
    let (n, c, g) = (number.clone(), choose.view(), f.clone());
    b.on_update(move |cx| {
        let used = slows(&cx.all) || cx.get(&g).is_some();
        n.set_hidden(!used);
        c.set_hidden(used);
    });
    b.setting(
        title,
        t("Hold a button to slow the pointer down, for small targets."),
        vec![number, choose.view()],
        &f,
    )
}

pub fn page() -> Page {
    let b = Builder::default();
    let strength = |title, note| {
        or_macos(
            &b,
            title,
            note,
            Range::fine(20.0, 0.69),
            &field!(pointer.acceleration),
            |r, v| r.pointer.acceleration = v,
            |a| a.pointer_of_mouse().1,
        )
    };
    // Without acceleration, macOS only multiplies by this number and ignores the normal speed, so there is one speed.
    let acceleration = strength(t("pointer|Strength"), "");
    let steady = strength(t("pointer|Speed"), "");
    let speed = or_macos(
        &b,
        t("pointer|Speed"),
        "",
        Range::new(0.0, 1.0, NORMAL_SPEED, "", 3),
        &field!(pointer.speed),
        |r, v| r.pointer.speed = v,
        |a| a.pointer_of_mouse().0,
    );
    let pace = speed.clone();
    let linear: Field<bool> = field!(pointer.linear);
    let (a, s) = (acceleration.clone(), steady.clone());
    b.on_update(move |cx| {
        let on = cx.get(&linear) == Some(true);
        a.set_hidden(on);
        pace.set_hidden(on);
        s.set_hidden(!on);
    });
    // The file says it the other way round, as macOS does.
    let accelerated = Field::new(
        |r: &Rule| r.pointer.linear.map(|l| !l),
        |r: &mut Rule, v: Option<bool>| r.pointer.linear = v.map(|on| !on),
    );
    let rows = card(vec![
        // Only one of them is visible.
        sections(0.0, vec![speed, steady]),
        b.toggle(
            t("pointer|Acceleration"),
            t("Fast moves go farther. Switch it off for games and drawing."),
            true,
            &accelerated,
        ),
        acceleration,
        slowed(&b),
    ]);

    let ms = |f: Field<u32>| {
        let g = f.clone();
        Field::new(move |r| f.get(r).map(f64::from), move |r, v: Option<f64>| g.write(r, v.map(|v| v as u32)))
    };
    // The details only matter when the first setting of a group is on.
    let when = |v: View, on: fn(&Rule) -> bool| {
        let row = v.clone();
        b.on_update(move |cx| row.set_hidden(!on(&cx.all)));
        v
    };
    let follows = |r: &Rule| r.pointer.focus_follows_pointer == Some(true);
    let scrolls = |r: &Rule| r.pointer.move_to_scroll.as_ref().is_some_and(|m| *m != MoveScroll::Off);
    let focus = card(vec![
        b.toggle(
            t("Point at a window to type in it"),
            t("The window under the pointer gets the keyboard without a click."),
            false,
            &field!(pointer.focus_follows_pointer),
        ),
        when(
            b.slider(
                t("Wait before switching"),
                t("How long the pointer has to rest on the window."),
                Range::new(0.0, 5000.0, 150.0, "ms", 0),
                &ms(field!(pointer.focus_delay_ms)),
            ),
            follows,
        ),
        when(
            b.toggle(t("Also bring the window to the front"), "", false, &field!(pointer.focus_raise)),
            follows,
        ),
    ]);

    let [moves, held] = move_to_scroll(&b);
    let moving = card(vec![
        moves,
        held,
        when(
            b.slider(t("scroll|Speed"), "", Range::factor(0.05, 20.0), &field!(pointer.move_to_scroll_speed)),
            scrolls,
        ),
        when(b.toggle(t("Reverse direction"), "", false, &field!(pointer.move_to_scroll_reverse)), scrolls),
    ]);
    let view = sections(
        26.0,
        vec![
            card(vec![PointerStage::new().canvas().view()]),
            section("", t("Your original values come back when mou is paused, quits, or is removed."), rows),
            section(t("Focus follows the pointer"), "", focus),
            section(t("Scroll by moving"), t("Made for trackballs, but it works with any mouse."), moving),
        ],
    );
    b.edits(view.clone());
    Page { view, updates: b.finish() }
}

/// When moving scrolls, and in a row of its own what to hold for that.
fn move_to_scroll(b: &Builder) -> [View; 2] {
    let f: Field<MoveScroll> = field!(pointer.move_to_scroll);
    let g = f.clone();
    let choices = [t("Never"), t("Always"), t("While holding")];
    let when = Popup::new(t("Moving scrolls the page"), &choices, move |i| {
        g.store(Some(match i {
            1 => MoveScroll::Always,
            2 => MoveScroll::Hold(Trigger::button(Button::MIDDLE)),
            _ => MoveScroll::Off,
        }));
    });
    let g = f.clone();
    let button = ButtonPicker::new(t("Button to hold"), move |t| {
        // The plain left button would make the Mac unusable.
        let t = if t.check().is_ok() { t } else { Trigger::button(Button::MIDDLE) };
        g.store(Some(MoveScroll::Hold(t)));
    });
    let held = line(t("Button to hold"), "", Some(button.view()));
    let choice = when.view();
    let (f2, h) = (f.clone(), held.clone());
    b.on_update(move |cx| {
        let now = cx.get(&f2).unwrap_or(MoveScroll::Off);
        when.select(match &now {
            MoveScroll::Off => 0,
            MoveScroll::Always => 1,
            MoveScroll::Hold(t) => {
                button.set(t);
                2
            }
        });
        h.set_hidden(!matches!(now, MoveScroll::Hold(_)));
    });
    [b.setting(t("Moving scrolls the page"), "", vec![choice], &f), held]
}
