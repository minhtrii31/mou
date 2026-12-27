//! Reverse, distance, speed, acceleration, smoothing, and what modifier keys do.

use crate::app::{App, with};
use crate::ui::art::{self, Notch, ScrollStage};
use crate::ui::bind::{Builder, Field, Range, edit_rule, field};
use crate::ui::settings::Page;
use mou_core::action::Distance;
use mou_core::config::{AxisLayer, Feel, ModifierAction, ModifierLayer, Rule, Smoothing};
use mou_core::curve::Style as Drawn;
use mou_core::text::t;
use mou_core::tf;
use mou_core::types::{MS, Ns};
use mou_sys::runloop::Timer;
use mou_sys::time;
use mou_sys::ui::{
    Align, Button, Label, Popup, Segments, Style, Tile, View, card, equal_row, line, padded, row, section,
    sections, spacer, wide,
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

    fn apply(self, a: &mut AxisLayer) {
        if Self::of(Some(a)) == self {
            return;
        }
        a.smooth = Some(if self == Self::Smooth { Smoothing::EaseInOut } else { Smoothing::Off });
        match self {
            Self::Smooth => {}
            Self::System => a.distance = Some(Distance::System),
            Self::Lines => a.distance = Some(Distance::Lines(3.0)),
            Self::Pixels => a.distance = Some(Distance::Pixels(60.0)),
        }
    }
}

pub fn page() -> Page {
    let b = Builder::default();
    let shown: Shown = Rc::default();
    // Another rule, or a change in the file, may treat the directions differently.
    let (s, last) = (shown.clone(), Cell::new(None));
    b.on_update(move |cx| {
        let now = Axes::of(&cx.rule());
        if last.replace(Some(cx.selected)) != Some(cx.selected) || s.get() == Axes::Both {
            s.set(now);
        }
    });

    let only = |modes: &'static [Mode], v: View| {
        let (view, s) = (v.clone(), shown.clone());
        b.on_update(move |cx| view.set_hidden(!modes.contains(&Mode::of(s.get().get(&cx.rule())))));
        v
    };
    const PLAIN: &[Mode] = &[Mode::System, Mode::Lines, Mode::Pixels];
    const SMOOTH: &[Mode] = &[Mode::Smooth];
    let mut way = vec![mode(&b, &shown)];
    way.push(only(SMOOTH, characters(&b, &shown)));
    way.extend(feel(&b, &shown).into_iter().map(|v| only(SMOOTH, v)));
    way.push(only(
        SMOOTH,
        b.toggle(t("Bounce at the end of a page"), t("As with a trackpad."), true, &field!(scroll.elastic)),
    ));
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
    way.push(only(
        &[Mode::Lines],
        line(title, fixed, Some(b.number(title, Range::new(1.0, 30.0, 3.0, "", 1), &lines))),
    ));
    way.push(only(
        &[Mode::Pixels],
        line(title, fixed, Some(b.number(title, Range::new(1.0, 500.0, 60.0, "px", 0), &pixels))),
    ));
    way.push(only(
        PLAIN,
        b.slider(
            t("wheel|Speed"),
            "",
            Range::factor(0.1, 10.0),
            &axis(&shown, |a| a.speed, |a, v| a.speed = v),
        ),
    ));
    way.push(only(
        PLAIN,
        b.slider(
            t("wheel|Acceleration"),
            t("Turning the wheel faster moves the page farther."),
            Range::new(0.0, 5.0, 0.0, "", 2),
            &axis(&shown, |a| a.acceleration, |a, v| a.acceleration = v),
        ),
    ));

    let view = sections(
        26.0,
        vec![
            stage(&b, &shown),
            section(
                "",
                "",
                card(vec![
                    direction(&b, &shown),
                    b.toggle(
                        t("Reverse direction"),
                        t("Only for the devices of this rule. The trackpad can stay as it is."),
                        false,
                        &axis(&shown, |a| a.reverse, |a, v| a.reverse = v),
                    ),
                ]),
            ),
            section(t("How the page moves"), "", card(way)),
            section(
                t("With a modifier key"),
                "",
                card(vec![
                    modifier(&b, t("⌘ Command"), |m| m.cmd, |m, v| m.cmd = v),
                    modifier(&b, t("⇧ Shift"), |m| m.shift, |m, v| m.shift = v),
                    modifier(&b, t("⌥ Option"), |m| m.option, |m, v| m.option = v),
                    modifier(&b, t("⌃ Control"), |m| m.ctrl, |m, v| m.ctrl = v),
                ]),
            ),
        ],
    );
    Page { view, updates: b.finish() }
}

fn direction(b: &Builder, shown: &Shown) -> View {
    let s = shown.clone();
    let titles = [t("Both"), t("Vertical"), t("Horizontal")];
    let which = Segments::new(t("Direction"), &titles, move |i| {
        s.set(Axes::ALL[i.min(2)]);
        if s.get() == Axes::Both {
            // From now on they are the same.
            edit_rule(|r| Axes::Both.edit(r, |_| {}));
        }
        with(App::refresh);
    })
    .even();
    let (w, s) = (which.clone(), shown.clone());
    b.on_update(move |_| w.select(Axes::ALL.iter().position(|a| *a == s.get()).unwrap_or(0)));
    line(t("Direction"), t("Choose one if the wheel should behave differently sideways."), Some(which.view()))
}

fn mode(b: &Builder, shown: &Shown) -> View {
    let s = shown.clone();
    let which = Segments::new(t("How the page moves"), &Mode::ALL.map(Mode::title), move |i| {
        let axes = s.get();
        edit_rule(|r| axes.edit(r, |a| Mode::ALL[i.min(3)].apply(a)));
    })
    .even();
    let note = Label::new("", Style::Note);
    let (w, n, s) = (which.clone(), note.clone(), shown.clone());
    b.on_update(move |cx| {
        let m = Mode::of(s.get().get(&cx.rule()));
        w.select(Mode::ALL.iter().position(|x| *x == m).unwrap_or(0));
        n.set(match m {
            Mode::Smooth => t("The page follows your hand and runs out softly."),
            Mode::System => t("The page jumps by what macOS makes of the wheel."),
            Mode::Lines | Mode::Pixels => t("Every notch moves the page equally far, however fast you turn."),
        });
    });
    wide(sections(8.0, vec![which.view(), note.view()]))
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
    let (s, shown, last) = (stage.clone(), shown.clone(), Cell::new(None));
    b.on_update(move |cx| {
        let n = notch(shown.get().get(&cx.rule()), shown.get() == Axes::Horizontal);
        s.set(n);
        let first = last.get().is_none();
        if last.replace(Some(n)) != Some(n) {
            once.set(Some(time::now() + if first { SETTLED * 2 } else { SETTLED }));
        }
    });
    let s = stage.clone();
    let one = Button::new(t("Turn One Notch"), move || s.play()).with_symbol("play.fill").glass();
    let c = stage.canvas();
    // In the middle of the diagram.
    c.place(&one.view(), 0.5, -6.0, 28.0, 0.5);
    c.view()
}

const COLUMNS: usize = 5;

/// What a character is like, for people who do not know its name.
fn about(s: Smoothing) -> &'static str {
    match s {
        Smoothing::Off => "",
        Smoothing::EaseInOut => t("Gets going and stops evenly. A good start if you are not sure."),
        Smoothing::EaseIn => t("Starts softly and gets faster the longer you turn."),
        Smoothing::EaseOut => t("Reacts quickly and stops soon."),
        Smoothing::Linear => t("Follows the wheel closely, with almost no run-out."),
        Smoothing::Quadratic => t("Slow turning stays slow, fast turning goes a bit farther."),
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

/// The characters as pictures to choose from.
fn characters(b: &Builder, shown: &Shown) -> View {
    let chosen: Rc<Cell<Smoothing>> = Rc::new(Cell::new(Smoothing::Off));
    let own: Rc<Cell<Option<Feel>>> = Rc::default();
    let tiles: Vec<_> = Smoothing::ALL
        .iter()
        .filter(|s| **s != Smoothing::Off)
        .map(|&kind| {
            let (c, o, s) = (chosen.clone(), own.clone(), shown.clone());
            let picture = art::curve_tile(move || {
                let on = c.get() == kind;
                let feel = o.get().filter(|_| on).unwrap_or(kind.feel());
                (Some(Drawn { kind, feel }), on)
            });
            let tile = Tile::new(t(kind.title()), &picture, move || {
                let axes = s.get();
                edit_rule(|r| {
                    axes.edit(r, |a| {
                        a.smooth = Some(kind);
                        a.feel = None;
                    });
                });
            });
            (kind, picture, tile)
        })
        .collect();
    let note = Label::new("", Style::Note);
    let s = shown.clone();
    let reset = Button::new(t("Original Numbers"), move || {
        let axes = s.get();
        edit_rule(|r| axes.edit(r, |a| a.feel = None));
    });
    let full = tiles.len() / COLUMNS * COLUMNS;
    let views = |part: &[(Smoothing, _, Tile)]| part.iter().map(|x| x.2.view()).collect::<Vec<View>>();
    let mut rows: Vec<View> = tiles[..full].chunks(COLUMNS).map(|c| equal_row(8.0, views(c))).collect();
    // What the chosen one is like stands in the room that the last row leaves.
    let text = sections(8.0, vec![note.view(), row(0.0, Align::Center, vec![reset.view(), spacer()])]);
    let mut last = views(&tiles[full..]);
    last.push(padded(text, 8.0, 6.0));
    rows.push(row(8.0, Align::Start, last));
    let (first, end) = (tiles[0].2.view(), views(&tiles[full..]));
    let s = shown.clone();
    b.on_update(move |cx| {
        let a = s.get().get(&cx.rule()).cloned().unwrap_or_default();
        chosen.set(a.smooth.unwrap_or(Smoothing::Off));
        own.set(a.feel);
        note.set(about(chosen.get()));
        reset.view().set_hidden(a.feel.is_none());
        for (kind, picture, tile) in &tiles {
            tile.set(chosen.get() == *kind);
            picture.redraw();
        }
    });
    let view = wide(sections(10.0, rows));
    // Only now they have a common parent.
    end.iter().for_each(|t| t.as_wide_as(&first));
    view
}

fn feel(b: &Builder, shown: &Shown) -> Vec<View> {
    let part = |get: fn(&Feel) -> f64, set: fn(&mut Feel, f64)| {
        let now = |a: &AxisLayer| a.feel.unwrap_or(a.smooth.unwrap_or(Smoothing::EaseInOut).feel());
        let (s1, s2) = (shown.clone(), shown.clone());
        Field::new(
            move |r| s1.get().get(r).map(|a| get(&now(a))),
            move |r, v| {
                s2.get().edit(r, |a| {
                    let mut f = now(a);
                    set(&mut f, v.unwrap_or_default());
                    a.feel = Some(f);
                });
            },
        )
    };
    let number =
        |title: &str, note: &str, r: Range, f: &Field<f64>| line(title, note, Some(b.number(title, r, f)));
    vec![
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
    let (p2, n2) = (p.clone(), number.clone());
    b.on_update(move |cx| {
        let now = f.get(&cx.rule()).unwrap_or(M::Default);
        let same = |a: &M| std::mem::discriminant(a) == std::mem::discriminant(&now);
        p2.select(options.iter().position(|o| same(&o.1)).unwrap_or(0));
        n2.set_hidden(!matches!(now, M::Speed(_)));
    });
    line(label, "", Some(row(8.0, Align::Center, vec![number, p.into()])))
}
