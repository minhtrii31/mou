//! mou's own pictures: the mouse, the path of one notch, and the stages on which they can be tried.
//!
//! Ember is always the hand (the wheel, a pressed button), and white or teal is always what the Mac does.

use mou_core::curve::{Drive, LINE_INPUT, Style};
use mou_core::text::{number, t};
use mou_core::tf;
use mou_core::types::{Button, MS};
use mou_sys::ui::{Canvas, Ink, Painter, Shape, Touch, Type};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

pub const EMBER: Ink = Ink::hex(0xFF_8A_4C);
const EMBER_LIGHT: Ink = Ink::hex(0xFF_B4_8A);
const EMBER_DEEP: Ink = Ink::hex(0xD9_5F_22);
pub const TIDE: Ink = Ink::hex(0x1F_8F_8C);
const WHITE: Ink = Ink::Rgb(1.0, 1.0, 1.0, 1.0);
const SHADE: Ink = Ink::Rgb(0.02, 0.12, 0.16, 1.0);

/// A curve and the points it was drawn with.
type Known = (Option<Style>, Vec<(f64, f64)>, f64);

const RADIUS: f64 = 18.0;

/// The ground of every stage, the same as in the app icon.
fn ground(p: &Painter) -> Shape {
    let s = Shape::rect(0.0, 0.0, p.width, p.height, RADIUS);
    if p.dark {
        p.gradient(&s, Ink::hex(0x1C_7C_77), Ink::hex(0x0B_36_45));
    } else {
        p.gradient(&s, Ink::hex(0x2F_B7_A6), Ink::hex(0x14_66_7A));
    }
    s
}

/// Text on the ground. High contrast makes it solid.
fn chalk(p: &Painter, share: f64) -> Ink {
    WHITE.faded(if p.strong { 1.0 } else { share })
}

/// Moves quickly at first and settles gently. From 0 to 1.
fn ease(x: f64) -> f64 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3)
}

/// What the drawn mouse shows.
#[derive(Clone, Copy, Default)]
pub struct Pose {
    /// Angle of the wheel in notches.
    pub wheel: f64,
    /// Pressed buttons, one bit each.
    pub pressed: u32,
}

impl Pose {
    const fn is_down(self, b: Button) -> bool {
        self.pressed & (1 << b.0) != 0
    }
}

/// Where the parts of the mouse are, as shares of its height around its center.
pub const fn part(b: Button) -> (f64, f64) {
    match b {
        Button::LEFT => (-0.17, -0.30),
        Button::RIGHT => (0.16, -0.19),
        Button::MIDDLE => (0.0, -0.285),
        Button::FORWARD => (-0.315, -0.045),
        _ => (-0.315, 0.095),
    }
}

/// The mouse from above, `h` points high, centered on a point.
pub fn mouse(p: &Painter, x: f64, y: f64, h: f64, turn: f64, pose: Pose) {
    p.placed(x, y, turn, h, || {
        // From here on, the mouse is one unit high.
        let half = 0.315;
        // The body, a little wider at the palm than at the fingers.
        let body = Shape::new()
            .from(0.0, -0.5)
            .curve((0.21, -0.5), (0.285, -0.36), (0.29, -0.17))
            .curve((0.295, -0.02), (half, 0.06), (half, 0.19))
            .curve((half, 0.385), (0.185, 0.5), (0.0, 0.5))
            .curve((-0.185, 0.5), (-half, 0.385), (-half, 0.19))
            .curve((-half, 0.06), (-0.295, -0.02), (-0.29, -0.17))
            .curve((-0.285, -0.36), (-0.21, -0.5), (0.0, -0.5))
            .close();
        // The side buttons lie under the body and stick out on the left.
        for (b, top) in [(Button::FORWARD, -0.105), (Button::BACK, 0.035)] {
            let down = pose.is_down(b);
            let s = Shape::rect(-0.335 + if down { 0.012 } else { 0.0 }, top, 0.1, 0.12, 0.028);
            if down {
                p.gradient(&s, EMBER_LIGHT, EMBER);
            } else {
                p.gradient(&s, Ink::hex(0xC9_DD_DF), Ink::hex(0x9D_BB_C0));
            }
        }
        p.shadowed(h * 0.035, h * 0.09, SHADE.faded(0.42), || {
            p.gradient(&body, Ink::hex(0xFF_FF_FF), Ink::hex(0xD5_E5_E8));
        });
        p.clipped(&body, || {
            // A pressed button gets the color of the hand.
            for (b, x) in [(Button::LEFT, -0.4), (Button::RIGHT, 0.0)] {
                if pose.is_down(b) {
                    p.gradient(
                        &Shape::rect(x, -0.55, 0.4, 0.46, 0.0),
                        EMBER_LIGHT.faded(0.95),
                        EMBER.faded(0.55),
                    );
                }
            }
            // Light from above, and shade where the hand rests.
            p.gradient(&Shape::rect(-0.2, -0.47, 0.4, 0.2, 0.1), WHITE.faded(0.9), WHITE.faded(0.0));
            p.gradient(&Shape::rect(-0.4, 0.2, 0.8, 0.32, 0.0), SHADE.faded(0.0), SHADE.faded(0.10));
            let seam = Ink::hex(0x9F_BE_C4);
            let across =
                Shape::new().from(-0.33, -0.10).curve((-0.14, -0.055), (0.14, -0.055), (0.33, -0.10));
            p.stroke(&across, seam, 0.010);
            p.stroke(&Shape::new().from(0.0, -0.5).line(0.0, -0.066), seam, 0.010);
        });
        p.stroke(&body, WHITE.faded(0.7), 0.006);
        wheel(p, pose);
    });
}

fn wheel(p: &Painter, pose: Pose) {
    let (w, h, y) = (0.094, 0.215, part(Button::MIDDLE).1);
    let slot = Shape::rect(-w / 2.0 - 0.016, y - h / 2.0 - 0.016, w + 0.032, h + 0.032, 0.07);
    p.gradient(&slot, Ink::hex(0x6E_93_9B), Ink::hex(0xA9_C6_CB));
    let tire = Shape::rect(-w / 2.0, y - h / 2.0, w, h, 0.047);
    p.gradient(&tire, EMBER_LIGHT, EMBER_DEEP);
    if pose.is_down(Button::MIDDLE) {
        p.fill(&tire, WHITE.faded(0.45));
    }
    p.clipped(&tire, || {
        // The grooves lie on a cylinder, so they get closer to each other at its ends.
        const GROOVES: usize = 14;
        for i in 0..GROOVES {
            let a = (i as f64 + pose.wheel * 1.5) / GROOVES as f64 * std::f64::consts::TAU;
            if a.cos() > 0.0 {
                let gy = y + a.sin() * h / 2.0;
                let s = Shape::new().from(-w, gy).line(w, gy);
                p.stroke(&s, EMBER_DEEP.faded(0.75 * a.cos()), 0.010);
            }
        }
        p.gradient_at(&tire, WHITE.faded(0.42), WHITE.faded(0.0), 0.0);
    });
}

/// How a page moves after a notch, for the stage.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Notch {
    /// `None`: the page jumps by `distance`.
    pub smooth: Option<Style>,
    pub distance: f64,
    pub reversed: bool,
    pub horizontal: bool,
}

/// Seconds that the path shows.
const SPAN: f64 = 1.0;

/// The path after one slow notch: shares of the time and of the distance. And the distance.
fn path(style: Style) -> (Vec<(f64, f64)>, f64) {
    let mut d = Drive::new(style);
    d.push(0, LINE_INPUT);
    let mut at = 0.0;
    let mut path: Vec<(f64, f64)> = (0..=200_u32)
        .map(|i| {
            at += d.read(u64::from(i) * 5 * MS);
            (f64::from(i) / 200.0, at)
        })
        .collect();
    path.iter_mut().for_each(|p| p.1 /= at.max(1.0));
    (path, at)
}

/// The strongest style reaches the top of its tile with one notch.
const FARTHEST: f64 = 215.0;

/// A notch that goes this far reaches the top of the stage.
const FULL: f64 = 160.0;

#[derive(Default)]
struct Roll {
    notch: Cell<Notch>,
    path: RefCell<Vec<(f64, f64)>>,
    /// Points that a notch goes.
    far: Cell<f64>,
    /// Position of the sheet and turns of the wheel before the running movement.
    sheet: Cell<f64>,
    turns: Cell<f64>,
    /// The part of a movement that is on the way.
    going: Cell<f64>,
}

impl Roll {
    /// Share of the distance after some seconds.
    fn share(&self, time: f64) -> f64 {
        let p = self.path.borrow();
        if p.is_empty() || time >= SPAN {
            return 1.0;
        }
        let at = (time / SPAN).max(0.0) * (p.len() - 1) as f64;
        let i = at as usize;
        let (a, b) = (p[i].1, p[(i + 1).min(p.len() - 1)].1);
        a + (b - a) * at.fract()
    }
}

/// Shows and plays the path of one notch.
#[derive(Clone)]
pub struct ScrollStage {
    canvas: Canvas,
    state: Rc<Roll>,
    /// When the running movement began, to catch the sheet where it is.
    began: Rc<Cell<f64>>,
}

const SCROLL_HEIGHT: f64 = 232.0;

impl ScrollStage {
    pub fn new() -> Self {
        let state = Rc::new(Roll::default());
        let s = state.clone();
        let canvas = Canvas::new(
            t("The path of a page in the second after one notch of the wheel"),
            SCROLL_HEIGHT,
            move |p| scroll_stage(p, &s),
        );
        let me = Self { canvas, state, began: Rc::default() };
        // A wheel above the sheet moves the sheet; elsewhere it scrolls the page as usual.
        let (s, c) = (me.state.clone(), me.canvas.clone());
        let width = Rc::new(Cell::new(0.0));
        me.canvas.on_touch(move |e| match e {
            Touch::Scroll { x, y: _, dx, dy, notched } => {
                width.set(c.width());
                if x < width.get() - SHEET - 40.0 {
                    return false;
                }
                let d = if s.notch.get().horizontal && dx != 0.0 { dx } else { dy };
                let d = if notched { d * 12.0 } else { d };
                s.sheet.set(s.sheet.get() + d);
                s.turns.set(s.turns.get() - d / 60.0);
                c.redraw();
                true
            }
            _ => false,
        });
        me
    }

    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }

    /// Shows the settings. A change plays once.
    pub fn set(&self, n: Notch) {
        let old = self.state.notch.replace(n);
        if old == n {
            return;
        }
        let (path, far) = n.smooth.map(path).unwrap_or((vec![], n.distance));
        self.state.path.replace(path);
        self.state.far.set(far);
        self.canvas.redraw();
    }

    /// One notch, now.
    pub fn play(&self) {
        let s = &self.state;
        // What a running movement has covered so far stays; the rest is added to the new one's start.
        let since = Canvas::now() - self.began.get();
        let done = s.going.get() * s.share(since);
        s.sheet.set(s.sheet.get() + done);
        s.turns.set(s.turns.get() + if s.going.get() == 0.0 { 0.0 } else { 1.0 });
        let n = s.notch.get();
        s.going.set(s.far.get().clamp(8.0, 130.0) * if n.reversed { 1.0 } else { -1.0 });
        self.began.set(Canvas::now());
        self.canvas.play(SPAN + 0.05);
    }
}

const SHEET: f64 = 132.0;

fn scroll_stage(p: &Painter, s: &Roll) {
    let all = ground(p);
    let n = s.notch.get();
    let share = s.share(p.time);
    let moved = s.going.get() * share;
    let turn = if s.going.get() == 0.0 { 0.0 } else { ease(p.time / 0.12) };
    p.clipped(&all, || {
        let right = p.width - SHEET - 34.0;
        sheet(p, right, 30.0, s.sheet.get() + moved, n.horizontal);
        let pose = Pose { wheel: (s.turns.get() + turn) * if n.reversed { -1.0 } else { 1.0 }, pressed: 0 };
        mouse(p, 92.0, 122.0, 168.0, 10.0, pose);

        // The path: time to the right, distance up.
        let (left, end) = (188.0, right - 34.0);
        let (top, bottom) = (52.0, 176.0);
        let at = |x: f64, y: f64| (left + x * (end - left), bottom - y * (bottom - top));
        let soft = chalk(p, 0.24);
        p.stroke(&Shape::polyline([at(0.0, 0.0), at(1.0, 0.0)]), soft, 1.0);
        for i in 0..=4_u32 {
            let (x, y) = at(f64::from(i) / 4.0, 0.0);
            p.stroke(&Shape::polyline([(x, y), (x, y + if i % 2 == 0 { 6.0 } else { 3.0 })]), soft, 1.0);
        }
        let label = Type::small(chalk(p, 0.78)).anchored(0.5);
        for (x, text) in [(0.0, "0".to_string()), (0.5, tf!("{} s", number(0.5, 1))), (1.0, tf!("{} s", 1))] {
            let (x, y) = at(x, 0.0);
            p.text(&text, x, y + 9.0, label);
        }

        let path = s.path.borrow();
        // A weak setting has to look weak.
        let level = (s.far.get() / FULL).clamp(0.08, 1.0);
        let at = |x: f64, y: f64| at(x, y * level);
        let jump = [at(0.0, 0.0), at(0.0, 1.0), at(1.0, 1.0)];
        if path.is_empty() {
            p.stroke(&Shape::polyline(jump), chalk(p, 0.95), 4.0);
        } else {
            p.stroke(&Shape::polyline(jump), soft, 1.5);
            let line = |points: &[(f64, f64)]| Shape::polyline(points.iter().map(|q| at(q.0, q.1)));
            let now = ((p.time / SPAN).min(1.0) * (path.len() - 1) as f64) as usize;
            let running = p.time < SPAN;
            // The area makes the shape readable from afar.
            let area = line(&path).line(at(1.0, 0.0).0, bottom).line(left, bottom).close();
            p.gradient(&area, WHITE.faded(0.20), WHITE.faded(0.02));
            p.stroke(&line(&path), chalk(p, if running { 0.35 } else { 0.95 }), 4.0);
            if running {
                p.stroke(&line(&path[..=now]), WHITE, 4.0);
            }
        }
        // The hand starts it, and during the movement the dot is where the page is.
        let (x, y) = if p.time < SPAN { at(p.time / SPAN, share) } else { at(0.0, 0.0) };
        p.shadowed(1.0, 6.0, SHADE.faded(0.5), || p.fill(&Shape::circle(x, y, 7.0), EMBER));
        p.stroke(&Shape::circle(x, y, 7.0), WHITE, 2.0);
    });
}

/// A sheet of paper that scrolls and never ends.
fn sheet(p: &Painter, x: f64, y: f64, offset: f64, horizontal: bool) {
    let paper = Shape::rect(x, y, SHEET, p.height, 12.0);
    p.shadowed(6.0, 18.0, SHADE.faded(0.45), || {
        p.fill(&paper, if p.dark { Ink::hex(0xE4_EE_EF) } else { WHITE });
    });
    let line = Ink::hex(0xC3_D6_D9);
    p.clipped(&paper, || {
        const WIDTHS: [f64; 9] = [0.52, 0.0, 0.92, 1.0, 0.86, 0.97, 0.58, 0.0, 0.0];
        const STEP: f64 = 15.0;
        let block = STEP * WIDTHS.len() as f64;
        let width = SHEET - 28.0;
        let (dx, dy) = if horizontal { (offset, 0.0) } else { (0.0, offset) };
        for b in -1..=3 {
            for c in if horizontal { -1..=1 } else { 0..=0 } {
                for (i, w) in WIDTHS.iter().enumerate().filter(|w| *w.1 > 0.0) {
                    let ly = y + 16.0 + dy.rem_euclid(block) + f64::from(b) * block + i as f64 * STEP;
                    let lx = x + 14.0 + dx.rem_euclid(SHEET) + f64::from(c) * SHEET;
                    let (h, ink) = if i == 0 { (8.0, TIDE) } else { (5.0, line) };
                    p.fill(&Shape::rect(lx, ly, width * w, h, 3.0), ink);
                }
            }
        }
    });
}

/// A small picture of a curve. `look` gives the curve and whether it is the chosen one.
pub fn curve_tile(look: impl Fn() -> (Option<Style>, bool) + 'static) -> Canvas {
    let known: RefCell<Known> = RefCell::default();
    Canvas::new("", 54.0, move |p| {
        let (curve, chosen) = look();
        let (w, h) = (p.width - 6.0, p.height - 6.0);
        let tile = Shape::rect(3.0, 3.0, w, h, 9.0);
        if p.dark {
            p.gradient(&tile, Ink::hex(0x1C_7C_77), Ink::hex(0x0F_46_55));
        } else {
            p.gradient(&tile, Ink::hex(0x36_BB_AA), Ink::hex(0x1D_7A_89));
        }
        let at = |x: f64, y: f64| (12.0 + x * (w - 18.0), 3.0 + h - 9.0 - y * (h - 18.0));
        let mut k = known.borrow_mut();
        if curve.is_some() && k.0 != curve {
            let (path, far) = curve.map(path).unwrap_or_default();
            // The root keeps weak styles visible next to strong ones.
            *k = (curve, path, (far / FARTHEST).sqrt().clamp(0.15, 1.0));
        }
        let line = match curve {
            Some(_) => Shape::polyline(k.1.iter().map(|q| at(q.0, q.1 * k.2))),
            None => Shape::polyline([at(0.0, 0.0), at(0.0, 1.0), at(1.0, 1.0)]),
        };
        p.stroke(&line, chalk(p, if chosen { 1.0 } else { 0.8 }), 2.5);
        if chosen {
            p.stroke(&Shape::rect(1.5, 1.5, p.width - 3.0, p.height - 3.0, 10.5), Ink::Accent, 3.0);
        }
    })
}

/// Leaves a mark where the pointer was, at even time steps.
#[derive(Clone)]
pub struct PointerStage {
    canvas: Canvas,
}

/// A mark every 1/50 second; they are gone after this many seconds.
const STEP: f64 = 0.02;
const FADE: f64 = 0.9;

#[derive(Default)]
struct Trail {
    /// Time and place, newest last.
    points: RefCell<VecDeque<(f64, f64, f64)>>,
}

impl Trail {
    fn at(&self, time: f64) -> Option<(f64, f64)> {
        let p = self.points.borrow();
        let i = p.partition_point(|q| q.0 <= time);
        let (a, b) = (p.get(i.checked_sub(1)?)?, p.get(i));
        // Without a later point, the pointer still rests here.
        let Some(b) = b else { return Some((a.1, a.2)) };
        let s = (time - a.0) / (b.0 - a.0).max(1e-6);
        Some((a.1 + (b.1 - a.1) * s, a.2 + (b.2 - a.2) * s))
    }

    /// Points per second during the last tenth of a second.
    fn speed(&self, now: f64) -> f64 {
        let p = self.points.borrow();
        let recent: Vec<_> = p.iter().filter(|q| now - q.0 < 0.1).collect();
        recent.windows(2).map(|w| (w[1].1 - w[0].1).hypot(w[1].2 - w[0].2)).sum::<f64>() / 0.1
    }
}

impl PointerStage {
    pub fn new() -> Self {
        let trail = Rc::new(Trail::default());
        let (tr, tr2) = (trail.clone(), trail);
        let canvas = Canvas::new(
            t("An area to try the pointer. It shows how fast the pointer moves."),
            190.0,
            move |p| pointer_stage(p, &tr),
        );
        let c = canvas.clone();
        canvas.on_touch(move |e| {
            let mut points = tr2.points.borrow_mut();
            match e {
                Touch::Move(x, y) => {
                    let now = Canvas::now();
                    points.push_back((now, x, y));
                    while points.front().is_some_and(|q| now - q.0 > FADE + 0.2) {
                        points.pop_front();
                    }
                    drop(points);
                    c.keep_moving(FADE + 0.1);
                    true
                }
                Touch::Leave => {
                    points.clear();
                    drop(points);
                    c.redraw();
                    false
                }
                _ => false,
            }
        });
        Self { canvas }
    }

    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }
}

fn pointer_stage(p: &Painter, trail: &Trail) {
    let all = ground(p);
    let now = Canvas::now();
    let middle = p.width / 2.0;
    p.clipped(&all, || {
        // A fine grid gives the eye something to measure with.
        let mut x = middle % 24.0;
        while x < p.width {
            let mut y = 11.0;
            while y < p.height {
                p.fill(&Shape::circle(x, y, 0.8), chalk(p, 0.2));
                y += 24.0;
            }
            x += 24.0;
        }
        if trail.points.borrow().is_empty() {
            let big = Type { size: 17.0, weight: 0.3, ink: WHITE, anchor: 0.0 };
            p.text(t("Move the pointer here"), 28.0, p.height / 2.0 - 22.0, big);
            let small = Type { size: 12.0, weight: 0.0, ink: chalk(p, 0.85), anchor: 0.0 };
            p.text(t("Wide gaps are fast, narrow gaps are slow."), 28.0, p.height / 2.0 + 4.0, small);
            // An example of what will be seen: fast in the middle, slow at both ends.
            let at = |s: f64| {
                let x = s * s * (3.0 - 2.0 * s);
                let y = 0.5 - 0.33 * (x * 5.2 - 0.6).sin();
                (p.width - 316.0 + x * 270.0, y * p.height)
            };
            for i in 0..=26 {
                let s = f64::from(i) / 26.0;
                let (x, y) = at(s);
                p.fill(&Shape::circle(x, y, 1.6 + 1.9 * s), WHITE.faded(0.25 + 0.6 * s));
            }
            let (x, y) = at(1.0);
            p.stroke(&Shape::circle(x, y, 13.0), EMBER, 2.5);
            return;
        }
        // The steps stay where they are instead of moving along with the clock.
        let first = ((now - FADE) / STEP).ceil();
        let count = (FADE / STEP) as i32;
        let marks: Vec<(f64, f64, f64)> = (0..count)
            .filter_map(|i| {
                let at = (first + f64::from(i)) * STEP;
                trail.at(at).map(|q| (1.0 - (now - at) / FADE, q.0, q.1))
            })
            .collect();
        for w in marks.windows(2) {
            let s = Shape::polyline([(w[0].1, w[0].2), (w[1].1, w[1].2)]);
            p.stroke(&s, WHITE.faded(0.35 * w[1].0), 1.5);
        }
        for (life, x, y) in &marks {
            p.fill(&Shape::circle(*x, *y, 1.5 + 2.0 * life), WHITE.faded(*life));
        }
        if let Some((x, y)) = trail.at(now) {
            p.stroke(&Shape::circle(x, y, 13.0), EMBER, 2.5);
        }
        let text = tf!("{} points per second", trail.speed(now).round());
        p.text(&text, p.width - 16.0, p.height - 26.0, Type::small(chalk(p, 0.85)).anchored(1.0));
    });
}

/// The mouse with lines from its buttons to the places where controls say what they do.
#[derive(Clone)]
pub struct ButtonStage {
    canvas: Canvas,
}

/// Distance of the labels from the middle, and the height of each: right side first.
pub const REACH: f64 = 118.0;
pub const CALLS: [(Button, f64, bool); 4] = [
    (Button::MIDDLE, 66.0, true),
    (Button::RIGHT, 150.0, true),
    (Button::FORWARD, 104.0, false),
    (Button::BACK, 184.0, false),
];

impl ButtonStage {
    /// `used` says which buttons have a mapping of their own.
    pub fn new(used: impl Fn(Button) -> bool + 'static) -> Self {
        let pressed = Rc::new(Cell::new(0_u32));
        let down = pressed.clone();
        let canvas = Canvas::new(t("The mouse from above, with what its buttons do"), 262.0, move |p| {
            button_stage(p, down.get(), &used);
        });
        let c = canvas.clone();
        canvas.on_touch(move |e| {
            let bits = pressed.get();
            let now = match e {
                Touch::Button(b, true) if b < 5 => bits | 1 << b,
                Touch::Button(b, false) if b < 5 => bits & !(1 << b),
                Touch::Leave => 0,
                _ => return false,
            };
            pressed.set(now);
            c.redraw();
            true
        });
        Self { canvas }
    }

    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }
}

fn button_stage(p: &Painter, pressed: u32, used: &dyn Fn(Button) -> bool) {
    let all = ground(p);
    p.clipped(&all, || {
        let (x, y, h) = (p.width / 2.0, 136.0, 214.0);
        mouse(p, x, y, h, 0.0, Pose { wheel: 0.0, pressed });
        for (b, ly, right) in CALLS {
            let (px, py) = part(b);
            let (px, py) = (x + px * h, y + py * h);
            let side = if right { 1.0 } else { -1.0 };
            let end = (x + side * (REACH - 10.0), ly);
            let lit = used(b) || pressed & (1 << b.0) != 0;
            let line =
                Shape::new().from(px, py).curve((px + side * 34.0, py), (end.0 - side * 34.0, end.1), end);
            // A line has to be visible on the white mouse and on the ground.
            p.stroke(&line, SHADE.faded(0.22), 3.5);
            p.stroke(&line, if lit { EMBER } else { WHITE }, 1.5);
            p.fill(&Shape::circle(px, py, 4.5), if lit { EMBER } else { Ink::hex(0x4C_7F_88) });
            p.stroke(&Shape::circle(px, py, 4.5), WHITE, 1.5);
            let name =
                Type { size: 11.0, weight: 0.23, ink: chalk(p, 0.92), anchor: if right { 0.0 } else { 1.0 } };
            p.text(&crate::ui::action::button_title(b), x + side * (REACH + 4.0), ly - 34.0, name);
        }
    });
}

/// The picture at the top of the setup window: the app icon, opened up.
pub fn welcome() -> Canvas {
    Canvas::new("", 214.0, |p| {
        let s = Shape::rect(0.0, 0.0, p.width, p.height, 0.0);
        if p.dark {
            p.gradient(&s, Ink::hex(0x1C_7C_77), Ink::hex(0x0B_36_45));
        } else {
            p.gradient(&s, Ink::hex(0x2F_B7_A6), Ink::hex(0x14_66_7A));
        }
        // The path of the icon, drawn once from the left to the right.
        let shown = ease(p.time / 1.1);
        let (w, h) = (p.width, p.height);
        let line = Shape::new()
            .from(-20.0, h - 26.0)
            .curve((w * 0.22, h - 26.0), (w * 0.24, h * 0.40), (w * 0.5, h * 0.40))
            .curve((w * 0.72, h * 0.40), (w * 0.82, h * 0.26), (w + 20.0, h * 0.26));
        p.clipped(&Shape::rect(-20.0, 0.0, (w + 40.0) * shown, h, 0.0), || {
            p.stroke(&line, WHITE.faded(0.30), 13.0);
        });
        mouse(p, w / 2.0, h / 2.0 + 12.0, 168.0, 14.0, Pose { wheel: shown * 2.0, pressed: 0 });
    })
}

/// A device, drawn small.
pub fn portrait() -> Canvas {
    Canvas::new("", 112.0, |p| {
        ground(p);
        mouse(p, p.width / 2.0, p.height / 2.0, 84.0, 10.0, Pose::default());
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mou_core::config::Smoothing;

    #[test]
    fn the_path_rises_to_the_full_distance() {
        for &kind in Smoothing::ALL {
            let c = Style { kind, feel: kind.feel() };
            let p = path(c).0;
            assert!(p.windows(2).all(|w| w[1].1 >= w[0].1 - 1e-9));
            assert!(p[0].1 < 0.1 && p.last().unwrap().1 > 0.8);
        }
    }

    #[test]
    fn the_sheet_follows_the_path() {
        let r = Roll::default();
        assert_eq!(r.share(0.0), 1.0, "without a curve, the page jumps");
        let kind = Smoothing::EaseInOut;
        r.path.replace(path(Style { kind, feel: kind.feel() }).0);
        assert!(r.share(0.0) < 0.1);
        assert!(r.share(0.1) < r.share(0.2));
        assert_eq!(r.share(f64::INFINITY), 1.0);
    }

    #[test]
    fn the_trail_knows_where_the_pointer_was() {
        let tr = Trail::default();
        tr.points.borrow_mut().extend([(1.0, 0.0, 0.0), (2.0, 10.0, 20.0)]);
        assert_eq!(tr.at(0.5), None);
        assert_eq!(tr.at(1.5), Some((5.0, 10.0)));
        assert_eq!(tr.at(9.0), Some((10.0, 20.0)));
    }
}
