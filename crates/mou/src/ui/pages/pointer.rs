//! Pointer speed, focus, and movement that scrolls.

use crate::app::{App, NORMAL_SPEED, or_system, with};
use crate::ui::action::ButtonPicker;
use crate::ui::art::PointerStage;
use crate::ui::bind::{Builder, Field, Range, field};
use crate::ui::settings::Page;
use mou_core::config::{MoveScroll, OrSystem, Rule};
use mou_core::text::t;
use mou_core::trigger::Trigger;
use mou_core::types::Button;
use mou_sys::ui::{Align, Popup, View, card, line, row, section, sections};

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
    let (g, g2) = (f.clone(), f.clone());
    let value = Field::new(
        move |r| or_system(g.get(r)),
        move |rule, v: Option<f64>| set(rule, v.map(OrSystem::Value)),
    );
    let number = b.number_or(title, r, &value, now);
    let g = f.clone();
    let who = Popup::new(title, &[t("As in System Settings"), t("Own value")], move |i| {
        let own = || with(now).flatten().map_or(r.default, |v| r.round(v));
        g.store(Some(if i == 0 { OrSystem::System } else { OrSystem::Value(own()) }));
    });
    let w = who.clone();
    b.on_update(move |cx| {
        let own = or_system(g2.get(&cx.rule())).is_some();
        w.select(usize::from(own));
    });
    line(title, note, Some(row(8.0, Align::Center, vec![number, who.into()])))
}

pub fn page() -> Page {
    let b = Builder::default();
    let strength = |title, note| {
        or_macos(
            &b,
            title,
            note,
            Range::new(0.0, 20.0, 0.69, "", 2),
            &field!(pointer.acceleration),
            |r, v| r.pointer.acceleration = v,
            |a| a.pointer_of_mouse().1,
        )
    };
    // Without acceleration, macOS only multiplies by this number and ignores the normal speed, so there is one speed.
    let acceleration = strength(t("pointer|Acceleration"), t("Fast moves go farther."));
    let steady = strength(t("pointer|Speed"), t("The number that is used for acceleration otherwise."));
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
        let on = linear.get(&cx.rule()) == Some(true);
        a.set_hidden(on);
        pace.set_hidden(on);
        s.set_hidden(!on);
    });
    let rows = card(vec![
        b.toggle(
            t("No acceleration"),
            t("The pointer moves in proportion to your hand. Good for games and drawing."),
            false,
            &field!(pointer.linear),
        ),
        speed,
        steady,
        acceleration,
        b.slider(
            t("When slowed down"),
            t("The speed that is left while you hold a button for “Slow the pointer”. Choose it on the Buttons page."),
            Range { default: 0.35, ..Range::factor(0.05, 1.0) },
            &field!(pointer.slow_factor),
        ),
    ]);

    let ms = |f: Field<u32>| {
        let g = f.clone();
        Field::new(move |r| f.get(r).map(f64::from), move |r, v: Option<f64>| g.write(r, v.map(|v| v as u32)))
    };
    // The details only matter when the first setting of a group is on.
    let when = |v: View, on: fn(&Rule) -> bool| {
        let row = v.clone();
        b.on_update(move |cx| row.set_hidden(!on(&cx.rule())));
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

    let moving = card(vec![
        move_to_scroll(&b),
        when(
            b.slider(t("scroll|Speed"), "", Range::factor(0.05, 20.0), &field!(pointer.move_to_scroll_speed)),
            scrolls,
        ),
        when(b.toggle(t("Reverse direction"), "", false, &field!(pointer.move_to_scroll_reverse)), scrolls),
    ]);
    let view = sections(
        26.0,
        vec![
            PointerStage::new().canvas().view(),
            section("", t("Your original values come back when mou is paused, quits, or is removed."), rows),
            section(t("Focus follows the pointer"), "", focus),
            section(t("Scroll by moving"), t("Made for trackballs, but it works with any mouse."), moving),
        ],
    );
    Page { view, updates: b.finish() }
}

fn move_to_scroll(b: &Builder) -> View {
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
    let view = row(8.0, Align::Center, vec![button.view(), when.view()]);
    b.on_update(move |cx| {
        let now = f.get(&cx.rule()).unwrap_or(MoveScroll::Off);
        when.select(match &now {
            MoveScroll::Off => 0,
            MoveScroll::Always => 1,
            MoveScroll::Hold(t) => {
                button.set(t);
                2
            }
        });
        button.view().set_hidden(!matches!(now, MoveScroll::Hold(_)));
    });
    line(t("Moving scrolls the page"), "", Some(view))
}
