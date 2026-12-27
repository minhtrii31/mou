//! Reverse, distance, speed, acceleration, smoothing, and what modifier keys do.

use crate::app::{App, with};
use crate::ui::art::{self, Notch, ScrollStage};
use crate::ui::bind::{Builder, Field, Range, edit_rule_over, field, settings_from_above};
use crate::ui::window::Page;
use mou_core::action::Distance;
use mou_core::config::{AxisLayer, Feel, Merge, ModifierAction, ModifierLayer, Rule, Smoothing};
use mou_core::curve::Style as Drawn;
use mou_core::text::t;
use mou_core::tf;
use mou_core::types::{MS, Ns};
use mou_sys::runloop::Timer;
use mou_sys::time;
use mou_sys::ui::{
    self, Align, Answer, Button, Label, Popup, Segments, Style, View, card, group, line, live_line, padded,
    row, section, sections, spacer, wide,
};
use std::cell::Cell;
use std::rc::Rc;

/// The directions that the page shows. Changes for both go to both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Axes {
    #[default]
    Both,
    Vertical,
    Horizontal,
}

impl Axes {
    const ALL: [Self; 3] = [Self::Both, Self::Vertical, Self::Horizontal];

    fn of(r: &Rule) -> Self {
        let empty = AxisLayer::default();
        let same =
            r.scroll.vertical.as_ref().unwrap_or(&empty) == r.scroll.horizontal.as_ref().unwrap_or(&empty);
        if same { Self::Both } else { Self::Vertical }
    }

    fn get(self, r: &Rule) -> Option<&AxisLayer> {
        if self == Self::Horizontal { &r.scroll.horizontal } else { &r.scroll.vertical }.as_ref()
    }

    fn edit(self, r: &mut Rule, f: impl FnOnce(&mut AxisLayer)) {
        let s = &mut r.scroll;
        f(if self == Self::Horizontal { &mut s.horizontal } else { &mut s.vertical }.get_or_insert_default());
        if self == Self::Both {
            s.horizontal.clone_from(&s.vertical);
        }
    }

    /// Makes both directions the same: the way the page moves up and down now, wherever that is set.
    fn join(r: &mut Rule, above: &Rule) {
        let mut both = combined(Self::Vertical.get(above), Self::Vertical.get(r));
        // What only counts sideways above would come back if nothing were said about it here.
        let feel = both.smooth.unwrap_or(Smoothing::Off).feel();
        if let Some(a) = Self::Horizontal.get(above) {
            both.reverse = both.reverse.or(a.reverse.map(|_| false));
            both.distance = both.distance.or(a.distance.map(|_| Distance::System));
            both.speed = both.speed.or(a.speed.map(|_| 1.0));
            both.acceleration = both.acceleration.or(a.acceleration.map(|_| 0.0));
            both.smooth = both.smooth.or(a.smooth.map(|_| Smoothing::Off));
            both.feel = both.feel.or(a.feel.map(|_| feel));
        }
        r.scroll.vertical = Some(both.clone());
        r.scroll.horizontal = Some(both);
    }
}

fn combined(above: Option<&AxisLayer>, own: Option<&AxisLayer>) -> AxisLayer {
    let mut a = above.cloned().unwrap_or_default();
    if let Some(own) = own {
        a.merge(own);
    }
    a
}

type Shown = Rc<Cell<Axes>>;

/// A field of the directions that are being shown.
fn axis<T: Clone + 'static>(
    shown: &Shown,
    get: fn(&AxisLayer) -> Option<T>,
    set: fn(&mut AxisLayer, Option<T>),
) -> Field<T> {
    let (a, b) = (shown.clone(), shown.clone());
    Field::new(move |r| a.get().get(r).and_then(get), move |r, v| b.get().edit(r, |a| set(a, v)))
}

/// Where the distance comes from. Only the settings that count for it are visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    System,
    Lines,
    Pixels,
    Smooth,
}

impl Mode {
    const ALL: [Self; 4] = [Self::Smooth, Self::System, Self::Lines, Self::Pixels];

    fn title(self) -> &'static str {
        match self {
            Self::System => t("As macOS"),
            Self::Lines => t("Lines"),
            Self::Pixels => t("Pixels"),
            Self::Smooth => t("Smooth"),
        }
    }

    fn of(a: Option<&AxisLayer>) -> Self {
        match a {
            Some(a) if a.smooth.is_some_and(|s| s != Smoothing::Off) => Self::Smooth,
            Some(AxisLayer { distance: Some(Distance::Lines(_)), .. }) => Self::Lines,
            Some(AxisLayer { distance: Some(Distance::Pixels(_)), .. }) => Self::Pixels,
            _ => Self::System,
        }
    }

    /// What a layer decides by itself, whatever is above it.
    fn decided(a: &AxisLayer) -> Option<Self> {
        match (a.smooth, a.distance) {
            (Some(Smoothing::Off), Some(_)) => Some(Self::of(Some(a))),
            (Some(s), _) if s != Smoothing::Off => Some(Self::Smooth),
            _ => None,
        }
    }

    /// Chooses this way in a rule. Everything is said that is needed to win over the rules above.
    fn apply(self, a: &mut AxisLayer, above: Option<&AxisLayer>) {
        if Self::decided(a) == Some(self) {
            return;
        }
        let now = combined(above, Some(a));
        a.smooth = Some(match now.smooth {
            _ if self != Self::Smooth => Smoothing::Off,
            Some(s) if s != Smoothing::Off => s,
            _ => Smoothing::EaseInOut,
        });
        match (self, now.distance) {
            (Self::Smooth, _) => {}
            (Self::System, _) => a.distance = Some(Distance::System),
            (Self::Lines, d @ Some(Distance::Lines(_))) | (Self::Pixels, d @ Some(Distance::Pixels(_))) => {
                a.distance = d;
            }
            (Self::Lines, _) => a.distance = Some(Distance::Lines(3.0)),
            (Self::Pixels, _) => a.distance = Some(Distance::Pixels(60.0)),
        }
    }
}

pub fn page() -> Page {
    let b = Builder::default();
    let shown: Shown = Rc::default();
    // Another rule, or a change in the file, may treat the directions differently.
    let (s, last) = (shown.clone(), Cell::new(None));
    b.on_update(move |cx| {
        let now = Axes::of(&cx.all);
        if last.replace(Some(cx.selected)) != Some(cx.selected) || s.get() == Axes::Both {
            s.set(now);
        }
    });

    let only = |modes: &'static [Mode], v: View| {
        let (view, s) = (v.clone(), shown.clone());
        b.on_update(move |cx| view.set_hidden(!modes.contains(&Mode::of(s.get().get(&cx.all)))));
        v
    };
    const PLAIN: &[Mode] = &[Mode::System, Mode::Lines, Mode::Pixels];
    const SMOOTH: &[Mode] = &[Mode::Smooth];
    let [response, speed, acceleration, inertia] = feel(&b, &shown);
    let bounce =
        b.toggle(t("Bounce at the end of a page"), t("As with a trackpad."), true, &field!(scroll.elastic));
    let s = shown.clone();
    let fine = b.fold(
        t("Fine-tuning"),
        t("The first moment and fast turning"),
        move |r| s.get().get(r).is_some_and(is_fine_tuned),
        vec![response, acceleration, bounce],
    );
    let lines = axis(
        &shown,
        |a| if let Some(Distance::Lines(n)) = a.distance { Some(n) } else { None },
        |a, v| a.distance = v.map(Distance::Lines),
    );
    let pixels = axis(
        &shown,
        |a| if let Some(Distance::Pixels(n)) = a.distance { Some(n) } else { None },
        |a, v| a.distance = v.map(Distance::Pixels),
    );
    let fixed = t("A fixed distance feels the same in every app.");
    let title = t("Distance per notch");
    let way = vec![
        mode(&b, &shown),
        only(SMOOTH, character(&b, &shown)),
        only(SMOOTH, speed),
        only(SMOOTH, inertia),
        only(SMOOTH, group(fine)),
        only(&[Mode::Lines], b.slider(title, fixed, Range::new(1.0, 30.0, 3.0, "", 1), &lines)),
        only(&[Mode::Pixels], b.slider(title, fixed, Range::new(1.0, 500.0, 60.0, "px", 0), &pixels)),
        only(
            PLAIN,
            b.slider(
                t("wheel|Speed"),
                "",
                Range::factor(0.1, 10.0),
                &axis(&shown, |a| a.speed, |a, v| a.speed = v),
            ),
        ),
        only(
            PLAIN,
            b.slider(
                t("wheel|Acceleration"),
                t("Turning the wheel faster moves the page farther."),
                Range::new(0.0, 5.0, 0.0, "", 2),
                &axis(&shown, |a| a.acceleration, |a, v| a.acceleration = v),
            ),
        ),
    ];

    let view = sections(
        26.0,
        vec![
            stage(&b, &shown),
            b.edits(section(
                "",
                "",
                card(vec![b.toggle(
                    t("Reverse direction"),
                    t("The page moves the other way. A rule for mice leaves the trackpad as it is."),
                    false,
                    &axis(&shown, |a| a.reverse, |a, v| a.reverse = v),
                )]),
            )),
            b.edits(section(t("How the page moves"), "", card(way))),
            b.edits(section(
                t("While holding a key"),
                t("Hold the key and turn the wheel."),
                card(vec![
                    modifier(&b, t("⌘ Command"), |m| m.cmd, |m, v| m.cmd = v),
                    modifier(&b, t("⇧ Shift"), |m| m.shift, |m, v| m.shift = v),
                    modifier(&b, t("⌥ Option"), |m| m.option, |m, v| m.option = v),
                    modifier(&b, t("⌃ Control"), |m| m.ctrl, |m, v| m.ctrl = v),
                ]),
            )),
        ],
    );
    Page { view, updates: b.finish() }
}

/// Whether numbers count that are folded away.
fn is_fine_tuned(a: &AxisLayer) -> bool {
    let Some(kind) = a.smooth.filter(|s| *s != Smoothing::Off) else { return false };
    let (now, usual) = (a.feel.unwrap_or(kind.feel()), kind.feel());
    now.response != usual.response || now.acceleration != usual.acceleration
}

/// Makes both directions the same. Asks first if that changes anything, and returns whether they are the same now.
pub fn join() -> bool {
    let differ = with(|a| {
        let mut all = settings_from_above(a);
        all.add_settings(a.config().rules.get(a.interface.selected()).unwrap_or(&Rule::default()));
        Axes::of(&all) != Axes::Both
    });
    if differ != Some(true) {
        return true;
    }
    let answer = ui::alert(
        t("Use the vertical settings for both directions?"),
        t("What this rule does differently sideways is replaced. You can undo it."),
        &[t("Use for Both"), t("Cancel")],
        false,
        None,
    );
    if answer != Answer(0) {
        return false;
    }
    edit_rule_over(Axes::join);
    true
}

fn direction(b: &Builder, shown: &Shown) -> View {
    let s = shown.clone();
    let titles = [t("Both"), t("Vertical"), t("Horizontal")];
    let which = Segments::new(t("Direction"), &titles, move |i| {
        let to = Axes::ALL[i.min(2)];
        if to == Axes::Both && !join() {
            return with(App::refresh).unwrap_or_default();
        }
        s.set(to);
        with(App::refresh);
    })
    .even();
    let (w, s) = (which.clone(), shown.clone());
    b.on_update(move |_| w.select(Axes::ALL.iter().position(|a| *a == s.get()).unwrap_or(0)));
    which.view().tip(t("Choose one if the wheel should behave differently sideways."))
}

fn mode(b: &Builder, shown: &Shown) -> View {
    let s = shown.clone();
    let title = t("How the page moves");
    let which = Segments::new(title, &Mode::ALL.map(Mode::title), move |i| {
        let axes = s.get();
        edit_rule_over(|r, above| axes.edit(r, |a| Mode::ALL[i.min(3)].apply(a, axes.get(above))));
    })
    .even();
    // The mode is what two settings say together. Taking it out of the rule removes both, and the numbers with them.
    let both: Field<()> = axis(
        shown,
        |a| (a.smooth.is_some() || a.distance.is_some()).then_some(()),
        |a, _| (a.smooth, a.distance, a.feel) = (None, None, None),
    );
    let note = Label::new("", Style::Note);
    // Next to it, where the mode comes from or the way back.
    let texts = sections(2.0, vec![note.view(), b.from(&both).view()]);
    let below = row(8.0, Align::Center, vec![texts, b.reset(title, &both)]);
    let (w, n, s) = (which.clone(), note.clone(), shown.clone());
    b.on_update(move |cx| {
        let m = Mode::of(s.get().get(&cx.all));
        w.select(Mode::ALL.iter().position(|x| *x == m).unwrap_or(0));
        n.set(match m {
            Mode::Smooth => t("The page follows your hand and runs out softly."),
            Mode::System => t("The page jumps by what macOS makes of the wheel."),
            Mode::Lines | Mode::Pixels => t("Every notch moves the page equally far, however fast you turn."),
        });
    });
    wide(sections(8.0, vec![which.view(), below]))
}

/// What the stage has to know about the rule.
fn notch(a: Option<&AxisLayer>, horizontal: bool) -> Notch {
    let a = a.cloned().unwrap_or_default();
    let distance = match a.distance {
        Some(Distance::Pixels(p)) => p,
        Some(Distance::Lines(l)) => l * 10.0,
        _ => 30.0,
    };
    Notch {
        smooth: style(&a),
        distance: distance * a.speed.unwrap_or(1.0),
        reversed: a.reverse == Some(true),
        horizontal,
    }
}

fn style(a: &AxisLayer) -> Option<Drawn> {
    let kind = a.smooth.filter(|s| *s != Smoothing::Off)?;
    Some(Drawn { kind, feel: a.feel.unwrap_or(kind.feel()) })
}

/// The stage plays when a change has settled, not for each step of a slider.
const SETTLED: Ns = 350 * MS;

fn stage(b: &Builder, shown: &Shown) -> View {
    let stage = ScrollStage::new();
    let s = stage.clone();
    let once = Rc::new(Timer::new(move || s.play()));
    let (s, axes, last) = (stage.clone(), shown.clone(), Cell::new(None));
    b.on_update(move |cx| {
        let n = notch(axes.get().get(&cx.all), axes.get() == Axes::Horizontal);
        s.set(n);
        // Nothing moves before the user has changed something.
        if last.replace(Some(n)).is_some_and(|old| old != n) {
            once.set(Some(time::now() + SETTLED));
        }
    });
    let s = stage.clone();
    let one = Button::new(t("Turn One Notch"), move || s.play());
    let foot = row(8.0, Align::Center, vec![direction(b, shown), spacer(), one.view()]);
    section(
        "",
        t("The path of a page in the second after one notch of the wheel"),
        card(vec![stage.canvas().view(), padded(foot, 14.0, 9.0)]),
    )
}

/// The characters that differ the most. They come first in the menu.
const COMMON: [Smoothing; 5] =
    [Smoothing::Smooth, Smoothing::EaseInOut, Smoothing::EaseOut, Smoothing::EaseIn, Smoothing::Linear];

/// What a character is like, for people who do not know its name.
fn about(s: Smoothing) -> &'static str {
    match s {
        Smoothing::Off => "",
        Smoothing::EaseInOut => t("Starts and stops evenly. Good if you are not sure."),
        Smoothing::EaseIn => t("Starts softly and gets faster the longer you turn."),
        Smoothing::EaseOut => t("Reacts quickly and stops soon."),
        Smoothing::Linear => t("Follows the wheel closely, with almost no run-out."),
        Smoothing::Quadratic => t("Slow stays slow, fast goes a bit farther."),
        Smoothing::Cubic => t("The difference between slow and fast turning is clear."),
        Smoothing::Quartic => t("Small movements are fine, a fast turn goes very far."),
        Smoothing::EaseOutCubic => t("Reacts at once and stops earlier than Ease Out."),
        Smoothing::EaseInOutCubic => t("Like Ease In Out, with more weight in the middle."),
        Smoothing::EaseOutQuartic => t("The quickest start and the shortest run-out."),
        Smoothing::EaseInOutQuartic => t("Like Ease In Out, with the strongest pull in the middle."),
        Smoothing::Smooth => t("Calm and flowing, with a long run-out."),
        Smoothing::Custom => t("A neutral start for your own numbers."),
    }
}

/// What a rule has to say so that a character has its original numbers: nothing, unless a rule above changes them.
fn original(kind: Smoothing, above: Option<&AxisLayer>) -> Option<Feel> {
    above.and_then(|a| a.feel).map(|_| kind.feel())
}

/// One row for the character. Its menu shows a curve and a few words for each; the large picture above the
/// chosen one.
fn character(b: &Builder, shown: &Shown) -> View {
    let title = t("Character");
    let others = Smoothing::ALL.iter().filter(|s| **s != Smoothing::Off && !COMMON.contains(s));
    // A line between the common ones and the others.
    let all: Rc<Vec<Option<Smoothing>>> =
        Rc::new(COMMON.iter().map(Some).chain([None]).chain(others.map(Some)).map(|s| s.copied()).collect());
    let titles: Vec<&str> = all.iter().map(|s| s.map_or("", |s| t(s.title()))).collect();
    let (s, a) = (shown.clone(), all.clone());
    let which = Popup::new(title, &titles, move |i| {
        let Some(kind) = a.get(i).copied().flatten() else { return };
        let axes = s.get();
        edit_rule_over(|r, above| {
            axes.edit(r, |a| {
                a.smooth = Some(kind);
                a.feel = original(kind, axes.get(above));
            });
        });
    });
    for (i, kind) in all.iter().enumerate().filter_map(|(i, s)| Some((i, (*s)?))) {
        which.describe(i, art::CURVE, art::curve(Drawn { kind, feel: kind.feel() }), about(kind));
    }
    let s = shown.clone();
    let reset = Button::symbol("arrow.counterclockwise", t("Original Numbers"), move || {
        let axes = s.get();
        edit_rule_over(|r, above| {
            let above = axes.get(above);
            let kind = combined(above, axes.get(r)).smooth.unwrap_or(Smoothing::EaseInOut);
            axes.edit(r, |a| a.feel = original(kind, above));
        });
    })
    .quiet();
    let note = Label::new("", Style::Note);
    let row = live_line(title, Some(&note), Some(row(8.0, Align::Center, vec![reset.view(), which.view()])));
    let numbers: Field<Feel> = axis(shown, |a| a.feel, |a, v| a.feel = v);
    let s = shown.clone();
    b.on_update(move |cx| {
        let a = s.get().get(&cx.all).cloned().unwrap_or_default();
        let kind = a.smooth.filter(|s| *s != Smoothing::Off).unwrap_or(Smoothing::EaseInOut);
        which.select(all.iter().position(|s| *s == Some(kind)).unwrap_or(0));
        note.set(&match cx.source(&numbers) {
            Some(rule) => format!("{} {}", about(kind), tf!("From “{}”", rule)),
            None => about(kind).into(),
        });
        reset.view().set_hidden(a.feel.is_none_or(|f| f == kind.feel()));
    });
    row
}

/// Response, speed, acceleration, and inertia.
fn feel(b: &Builder, shown: &Shown) -> [View; 4] {
    let part = |get: fn(&Feel) -> f64, set: fn(&mut Feel, f64)| {
        let now = |a: &AxisLayer| a.feel.unwrap_or(a.smooth.unwrap_or(Smoothing::EaseInOut).feel());
        let (s1, s2) = (shown.clone(), shown.clone());
        Field::new(
            move |r| s1.get().get(r).map(|a| get(&now(a))),
            move |r, v| {
                let above = with(settings_from_above).unwrap_or_default();
                let axes = s2.get();
                let mut f = now(&combined(axes.get(&above), axes.get(r)));
                set(&mut f, v.unwrap_or_default());
                axes.edit(r, |a| a.feel = Some(f));
            },
        )
    };
    let number =
        |title: &str, note: &str, r: Range, f: &Field<f64>| line(title, note, Some(b.number(title, r, f)));
    [
        number(
            t("Response"),
            t("Higher: the page follows the wheel at once. Lower: it starts softly."),
            Range::fine(2.0, 0.68),
            &part(|f| f.response, |f, v| f.response = v),
        ),
        number(
            t("wheel|Speed"),
            t("How far one notch goes."),
            Range::fine(8.0, 1.0),
            &part(|f| f.speed, |f, v| f.speed = v),
        ),
        number(
            t("wheel|Acceleration"),
            t("How much farther the page goes when you turn faster."),
            Range::fine(8.0, 1.0),
            &part(|f| f.acceleration, |f, v| f.acceleration = v),
        ),
        number(
            t("Inertia"),
            t("How long the page runs on when you stop. 0: not at all."),
            Range::fine(8.0, 0.74),
            &part(|f| f.inertia, |f, v| f.inertia = v),
        ),
    ]
}

fn modifier(
    b: &Builder,
    label: &str,
    get: fn(&ModifierLayer) -> Option<ModifierAction>,
    set: fn(&mut ModifierLayer, Option<ModifierAction>),
) -> View {
    use ModifierAction as M;
    let options: [(&str, ModifierAction); 10] = [
        (t("As without mou"), M::Default),
        (t("Scroll as if it were not pressed"), M::Ignore),
        (t("Switch direction"), M::SwitchAxis),
        (t("Change the speed"), M::Speed(3.0)),
        (t("Zoom (⌘+ and ⌘−)"), M::Zoom),
        (t("Zoom, reversed"), M::ZoomReversed),
        (t("Pinch zoom"), M::Pinch),
        (t("Pinch zoom, reversed"), M::PinchReversed),
        (t("Rotate, as with two fingers"), M::Rotate),
        (t("Rotate, reversed"), M::RotateReversed),
    ];
    let f = Field::new(
        move |r| r.scroll.modifiers.as_ref().and_then(get),
        move |r, v| set(r.scroll.modifiers.get_or_insert_default(), v),
    );
    let g = f.clone();
    let p = Popup::new(label, &options.map(|o| o.0), move |i| {
        // “As without mou” is also what an empty rule does, but it can override an earlier rule.
        g.store(options.get(i).map(|o| o.1));
    });
    let speed = Field::new(
        {
            let f = f.clone();
            move |r| match f.get(r) {
                Some(M::Speed(s)) => Some(s),
                _ => None,
            }
        },
        move |r, v| set(r.scroll.modifiers.get_or_insert_default(), v.map(M::Speed)),
    );
    let number = b.number(&tf!("Speed with {}", label), Range::factor(0.1, 20.0), &speed);
    let (p2, n2, g) = (p.clone(), number.clone(), f.clone());
    b.on_update(move |cx| {
        let now = cx.get(&g).unwrap_or(M::Default);
        let same = |a: &M| std::mem::discriminant(a) == std::mem::discriminant(&now);
        p2.select(options.iter().position(|o| same(&o.1)).unwrap_or(0));
        n2.set_hidden(!matches!(now, M::Speed(_)));
    });
    b.setting(label, "", vec![number, p.into()], &f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_way_wins_over_the_rules_above() {
        let smooth = AxisLayer {
            smooth: Some(Smoothing::Cubic),
            distance: Some(Distance::Lines(5.0)),
            ..Default::default()
        };
        for mode in Mode::ALL {
            let mut own = AxisLayer::default();
            mode.apply(&mut own, Some(&smooth));
            assert_eq!(Mode::of(Some(&combined(Some(&smooth), Some(&own)))), mode);
            assert_eq!(Mode::decided(&own), Some(mode));
        }
        // Numbers that are there already stay.
        let mut own = AxisLayer::default();
        Mode::Lines.apply(&mut own, Some(&smooth));
        assert_eq!(own.distance, Some(Distance::Lines(5.0)));
        let mut own = AxisLayer::default();
        Mode::Smooth.apply(&mut own, Some(&smooth));
        assert_eq!(own.smooth, Some(Smoothing::Cubic));
        // Choosing the same again changes nothing.
        let mut own = smooth.clone();
        Mode::Smooth.apply(&mut own, None);
        assert_eq!(own, smooth);
    }

    #[test]
    fn joined_directions_are_the_same_whatever_is_above() {
        let reversed = |on| Some(AxisLayer { reverse: Some(on), ..Default::default() });
        let mut above = Rule::default();
        above.scroll.horizontal = reversed(true);
        let mut own = Rule::default();
        own.scroll.vertical = reversed(false);
        Axes::join(&mut own, &above);
        let mut all = above.clone();
        all.add_settings(&own);
        assert_eq!(Axes::of(&all), Axes::Both);
        assert_eq!(all.scroll.horizontal, reversed(false));

        // Something that only counts sideways above does not come back.
        let mut above = Rule::default();
        above.scroll.horizontal = Some(AxisLayer { speed: Some(3.0), ..Default::default() });
        let mut own = Rule::default();
        Axes::join(&mut own, &above);
        let mut all = above.clone();
        all.add_settings(&own);
        assert_eq!(Axes::of(&all), Axes::Both);
    }
}
