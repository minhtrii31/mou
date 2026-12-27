//! Pictures that explain a setting: the mouse from above, the path of one notch, and places to try things.
//!
//! They are drawn with thin lines in the colors of the system. The accent color is for what moves or is in use.

use mou_core::curve::{Drive, LINE_INPUT, Style};
use mou_core::text::{number, t};
use mou_core::tf;
use mou_core::types::{Button, MS};
use mou_sys::ui::{Canvas, Ink, Painter, Shape, Style as Text, Touch, Type};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

/// How wide the lines of all pictures are.
const LINE: f64 = 1.25;

/// Lines that only help to read the picture. High contrast makes them clearer.
fn quiet(p: &Painter) -> Ink {
    if p.strong { Ink::Secondary } else { Ink::Tertiary }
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
fn mouse(p: &Painter, x: f64, y: f64, h: f64, pose: Pose) {
    body(p, x, y, h, pose);
    p.placed(x, y, h, || wheel(p, pose, LINE / h));
}

/// The mouse without its wheel.
fn body(p: &Painter, x: f64, y: f64, h: f64, pose: Pose) {
    let line = LINE / h;
    p.placed(x, y, h, || {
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
            let s = Shape::rect(-0.335, top, 0.1, 0.12, 0.028);
            p.fill(&s, Ink::Background);
            if pose.is_down(b) {
                p.fill(&s, Ink::Accent);
            }
            p.stroke(&s, Ink::Secondary, line);
        }
        p.fill(&body, Ink::Background);
        p.clipped(&body, || {
            for (b, x) in [(Button::LEFT, -0.4), (Button::RIGHT, 0.0)] {
                if pose.is_down(b) {
                    p.fill_faded(&Shape::rect(x, -0.55, 0.4, 0.475, 0.0), Ink::Accent, 0.3);
                }
            }
            let across =
                Shape::new().from(-0.33, -0.10).curve((-0.14, -0.055), (0.14, -0.055), (0.33, -0.10));
            p.stroke(&across, quiet(p), line);
            p.stroke(&Shape::new().from(0.0, -0.5).line(0.0, -0.066), quiet(p), line);
        });
        p.stroke(&body, Ink::Secondary, line);
    });
}

fn wheel(p: &Painter, pose: Pose, line: f64) {
    let (w, h, y) = (0.094, 0.215, part(Button::MIDDLE).1);
    let tire = Shape::rect(-w / 2.0, y - h / 2.0, w, h, 0.047);
    p.fill(&tire, Ink::Background);
    if pose.is_down(Button::MIDDLE) {
        p.fill_faded(&tire, Ink::Accent, 0.3);
    }
    p.clipped(&tire, || {
        // The grooves lie on a cylinder, so they get closer to each other at its ends.
        const GROOVES: usize = 14;
        for i in 0..GROOVES {
            let a = (i as f64 + pose.wheel * 1.5) / GROOVES as f64 * std::f64::consts::TAU;
            if a.cos() > 0.0 {
                let gy = y + a.sin() * h / 2.0;
                p.stroke_faded(&Shape::new().from(-w, gy).line(w, gy), Ink::Accent, line, a.cos());
            }
        }
    });
    p.stroke(&tire, Ink::Accent, line);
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
    /// Whether the picture moves, and when that began, to catch the sheet where it is.
    running: Cell<bool>,
    began: Cell<f64>,
}

impl Roll {
    fn is_running(&self) -> bool {
        self.running.get() && Canvas::now() - self.began.get() < SPAN
    }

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
    /// What moves, on top of the rest.
    top: Canvas,
    state: Rc<Roll>,
}

const SCROLL_HEIGHT: f64 = 190.0;

impl ScrollStage {
    pub fn new() -> Self {
        let state = Rc::new(Roll::default());
        let s = state.clone();
        let canvas = Canvas::new(
            // The text below it says what it shows.
            "",
            SCROLL_HEIGHT,
            move |p| scroll_stage(p, &s),
        );
        let (s, s2) = (state.clone(), state.clone());
        let top = canvas.moving(
            move |p| scroll_moving(p, &s),
            // At the end, the path gets its full color back.
            move || !s2.is_running() && s2.running.replace(false),
        );
        let me = Self { canvas, top, state };
        // A wheel above the sheet moves the sheet; elsewhere it scrolls the page as usual.
        let (s, top) = (me.state.clone(), me.top.clone());
        me.canvas.on_touch(move |c, e| match e {
            Touch::Scroll { x, y: _, dx, dy, notched } => {
                if x < c.width() - SHEET - 28.0 {
                    return false;
                }
                let d = if s.notch.get().horizontal && dx != 0.0 { dx } else { dy };
                let d = if notched { d * 12.0 } else { d };
                s.sheet.set(s.sheet.get() + d);
                s.turns.set(s.turns.get() - d / 60.0);
                top.redraw();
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
        self.top.redraw();
    }

    /// One notch, now.
    pub fn play(&self) {
        let s = &self.state;
        // What a running movement has covered so far stays; the rest is added to the new one's start.
        let since = Canvas::now() - s.began.get();
        let done = s.going.get() * s.share(since);
        s.sheet.set(s.sheet.get() + done);
        s.turns.set(s.turns.get() + if s.going.get() == 0.0 { 0.0 } else { 1.0 });
        let n = s.notch.get();
        s.going.set(s.far.get().clamp(8.0, 130.0) * if n.reversed { 1.0 } else { -1.0 });
        s.began.set(Canvas::now());
        s.running.set(self.top.play(SPAN + 0.05));
        self.canvas.redraw();
    }
}

const SHEET: f64 = 116.0;

/// Middle and height of the mouse.
const MOUSE: (f64, f64, f64) = (72.0, SCROLL_HEIGHT / 2.0, 142.0);

/// The left edge of the sheet, and its distance from the top and the bottom.
fn sheet_at(p: &Painter) -> (f64, f64) {
    (p.width - SHEET - 22.0, 20.0)
}

/// Where a point of the path is: time to the right, distance up.
fn place(p: &Painter, x: f64, y: f64) -> (f64, f64) {
    let (left, end) = (156.0, sheet_at(p).0 - 34.0);
    let (top, bottom) = (26.0, p.height - 38.0);
    (left + x * (end - left), bottom - y * (bottom - top))
}

/// How high the path is. A weak setting has to look weak.
fn level(s: &Roll) -> f64 {
    (s.far.get() / FULL).clamp(0.08, 1.0)
}

/// What stays as it is while the page moves.
fn scroll_stage(p: &Painter, s: &Roll) {
    let (x, y) = sheet_at(p);
    let paper = Shape::rect(x, y, SHEET, p.height - 2.0 * y, 8.0);
    p.fill(&paper, Ink::Background);
    p.stroke(&paper, quiet(p), 1.0);
    body(p, MOUSE.0, MOUSE.1, MOUSE.2, Pose::default());

    let at = |x: f64, y: f64| place(p, x, y);
    p.stroke(&Shape::polyline([at(0.0, 0.0), at(1.0, 0.0)]), quiet(p), 1.0);
    for i in 0..=4_u32 {
        let (x, y) = at(f64::from(i) / 4.0, 0.0);
        let tick = Shape::polyline([(x, y), (x, y + if i % 2 == 0 { 6.0 } else { 3.0 })]);
        p.stroke(&tick, quiet(p), 1.0);
    }
    let label = Type::small(Ink::Text).anchored(0.5);
    for (x, text) in [(0.0, "0".to_string()), (0.5, tf!("{} s", number(0.5, 1))), (1.0, tf!("{} s", 1))] {
        let (x, y) = at(x, 0.0);
        p.text(&text, x, y + 9.0, label);
    }

    let path = s.path.borrow();
    let at = |x: f64, y: f64| at(x, y * level(s));
    let jump = Shape::polyline([at(0.0, 0.0), at(0.0, 1.0), at(1.0, 1.0)]);
    if path.is_empty() {
        p.stroke(&jump, Ink::Accent, 2.5);
    } else {
        // How far it goes in the end, and that a wheel alone would jump there.
        p.stroke(&jump, quiet(p), 1.0);
        let line = Shape::polyline(path.iter().map(|q| at(q.0, q.1)));
        p.stroke_faded(&line, Ink::Accent, 2.5, if s.is_running() { 0.35 } else { 1.0 });
    }
}

/// What moves: the page, the wheel, and the way along the path.
fn scroll_moving(p: &Painter, s: &Roll) {
    let n = s.notch.get();
    let share = s.share(p.time);
    let turn = if s.going.get() == 0.0 { 0.0 } else { ease(p.time / 0.12) };
    let (x, y) = sheet_at(p);
    sheet(p, x, y, s.sheet.get() + s.going.get() * share, n.horizontal);
    let pose = Pose { wheel: (s.turns.get() + turn) * if n.reversed { -1.0 } else { 1.0 }, pressed: 0 };
    p.placed(MOUSE.0, MOUSE.1, MOUSE.2, || wheel(p, pose, LINE / MOUSE.2));

    let path = s.path.borrow();
    let at = |x: f64, y: f64| place(p, x, y * level(s));
    if p.time < SPAN && !path.is_empty() {
        let now = (p.time / SPAN * (path.len() - 1) as f64) as usize;
        p.stroke(&Shape::polyline(path[..=now].iter().map(|q| at(q.0, q.1))), Ink::Accent, 2.5);
    }
    // During the movement, the dot is where the page is.
    let (x, y) = if p.time < SPAN { at(p.time / SPAN, share) } else { at(0.0, 0.0) };
    let dot = Shape::circle(x, y, 5.0);
    p.fill(&dot, Ink::Background);
    p.stroke(&dot, Ink::Accent, 2.0);
}

/// The lines of a page that scrolls and never ends.
fn sheet(p: &Painter, x: f64, y: f64, offset: f64, horizontal: bool) {
    // Inside of the edge.
    let paper = Shape::rect(x + 0.5, y + 0.5, SHEET - 1.0, p.height - 2.0 * y - 1.0, 7.5);
    p.clipped(&paper, || {
        const WIDTHS: [f64; 9] = [0.52, 0.0, 0.92, 1.0, 0.86, 0.97, 0.58, 0.0, 0.0];
        const STEP: f64 = 13.0;
        let block = STEP * WIDTHS.len() as f64;
        let width = SHEET - 28.0;
        let (dx, dy) = if horizontal { (offset, 0.0) } else { (0.0, offset) };
        // One shape for each color, which is much faster than a line at a time.
        let (mut heads, mut lines) = (Shape::new(), Shape::new());
        for b in -1..=3 {
            for c in if horizontal { -1..=1 } else { 0..=0 } {
                for (i, w) in WIDTHS.iter().enumerate().filter(|w| *w.1 > 0.0) {
                    let ly = y + 16.0 + dy.rem_euclid(block) + f64::from(b) * block + i as f64 * STEP;
                    let lx = x + 14.0 + dx.rem_euclid(SHEET) + f64::from(c) * SHEET;
                    let all = if i == 0 { &mut heads } else { &mut lines };
                    *all = std::mem::take(all).from(lx, ly).line(lx + width * w, ly);
                }
            }
        }
        p.stroke(&heads, Ink::Accent, 2.0);
        p.stroke(&lines, quiet(p), 2.0);
    });
}

/// How wide and how high the picture of a curve in a menu is.
pub const CURVE: (f64, f64) = (30.0, 22.0);

/// A small picture of the usual curve of a character.
pub fn curve(style: Style) -> impl Fn(&Painter) + 'static {
    let (path, far) = path(style);
    // The root keeps weak styles visible next to strong ones.
    let level = (far / FARTHEST).sqrt().clamp(0.3, 1.0);
    // The characters differ in the beginning. After that, all of them stand still.
    let path: Vec<_> = path.into_iter().filter(|q| q.0 <= 0.5).map(|q| (q.0 * 2.0, q.1)).collect();
    move |p| {
        let at =
            |q: &(f64, f64)| (2.0 + q.0 * (p.width - 4.0), p.height - 3.0 - q.1 * level * (p.height - 6.0));
        p.stroke(&Shape::polyline(path.iter().map(at)), Ink::Text, LINE);
    }
}

/// Leaves a mark where the pointer was, at even time steps.
#[derive(Clone)]
pub struct PointerStage {
    canvas: Canvas,
}

/// A mark every 1/50 second; they are gone after this many seconds.
const STEP: f64 = 0.02;
const FADE: f64 = 0.9;

/// How long the picture takes to change between the explanation and the trail.
const TURN: f64 = 0.25;

/// A place of the pointer on the clock of the picture.
#[derive(Clone, Copy, Debug)]
struct Spot {
    time: f64,
    x: f64,
    y: f64,
    /// The pointer has come in here, so there is no way from the spot before.
    first: bool,
}

#[derive(Default)]
struct Trail {
    /// Newest last.
    spots: RefCell<VecDeque<Spot>>,
    /// Whether the pointer is here, and since when.
    here: Cell<(bool, f64)>,
    /// The number at the corner. It follows the real one slowly enough to be read.
    shown: Cell<(f64, f64)>,
    /// Between the explanation and the trail, as the lower picture shows it.
    drawn: Cell<f64>,
}

impl Trail {
    fn add(&self, time: f64, x: f64, y: f64) {
        let first = !self.here.get().0;
        if first {
            self.turn(true, time);
        }
        let mut s = self.spots.borrow_mut();
        // Two events can come with the same time.
        if s.back().is_some_and(|q| q.time >= time) {
            s.pop_back();
        }
        s.push_back(Spot { time, x, y, first });
        while s.front().is_some_and(|q| time - q.time > FADE + 0.2) {
            s.pop_front();
        }
    }

    /// The pointer has come or gone. A change on the way turns around where it is.
    fn turn(&self, here: bool, now: f64) {
        let done = self.live(now);
        let done = if here { done } else { 1.0 - done };
        self.here.set((here, now - done * TURN));
    }

    /// 0 shows the explanation, 1 the trail.
    fn live(&self, now: f64) -> f64 {
        let (here, since) = self.here.get();
        if since == 0.0 {
            return 0.0;
        }
        let share = ((now - since) / TURN).clamp(0.0, 1.0);
        if here { share } else { 1.0 - share }
    }

    /// Where the pointer was. Not after the last event: the next one would move a mark that is already there,
    /// and the trail would twitch.
    fn at(&self, time: f64) -> Option<(f64, f64)> {
        let p = self.spots.borrow();
        let i = p.partition_point(|q| q.time <= time);
        let (a, b) = (p.get(i.checked_sub(1)?)?, p.get(i)?);
        if b.first {
            return None;
        }
        let s = (time - a.time) / (b.time - a.time).max(1e-6);
        Some((a.x + (b.x - a.x) * s, a.y + (b.y - a.y) * s))
    }

    /// Points per second during the last tenth of a second.
    fn speed(&self, now: f64) -> f64 {
        let p = self.spots.borrow();
        let recent: Vec<_> = p.iter().filter(|q| now - q.time < 0.1).collect();
        let way = |w: &[&Spot]| if w[1].first { 0.0 } else { (w[1].x - w[0].x).hypot(w[1].y - w[0].y) };
        recent.windows(2).map(way).sum::<f64>() / 0.1
    }

    /// The speed for the corner, smoothed and in steps of ten.
    fn number(&self, now: f64) -> f64 {
        let (old, before) = self.shown.get();
        let new = old + (self.speed(now) - old) * (1.0 - (-(now - before).max(0.0) / 0.12).exp());
        self.shown.set((new, now));
        (new / 10.0).round() * 10.0
    }
}

impl PointerStage {
    pub fn new() -> Self {
        let trail = Rc::new(Trail::default());
        let (tr, tr2, tr3, tr4) = (trail.clone(), trail.clone(), trail.clone(), trail);
        let canvas = Canvas::new(
            t("An area to try the pointer. It shows how fast the pointer moves."),
            POINTER_HEIGHT,
            move |p| pointer_stage(p, &tr),
        );
        let top = canvas
            .moving(move |p| pointer_moving(p, &tr3), move || tr4.live(Canvas::now()) != tr4.drawn.get());
        canvas.on_touch(move |_, e| {
            match e {
                Touch::Move { x, y, at } => tr2.add(at, x, y),
                // The marks fade as always.
                Touch::Leave => tr2.turn(false, Canvas::now()),
                _ => return false,
            }
            top.keep_moving(FADE + TURN);
            true
        });
        Self { canvas }
    }

    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }
}

const POINTER_HEIGHT: f64 = 168.0;

/// A fine grid gives the eye something to measure with.
fn grid(p: &Painter) -> Shape {
    let mut grid = Shape::new();
    let mut x = (p.width / 2.0) % 24.0;
    while x < p.width {
        let mut y = 12.0;
        while y < p.height {
            grid = grid.and(&Shape::circle(x, y, 0.75));
            y += 24.0;
        }
        x += 24.0;
    }
    grid
}

fn ring(p: &Painter, x: f64, y: f64) {
    p.fill(&Shape::circle(x, y, 4.0), Ink::Accent);
    p.stroke(&Shape::circle(x, y, 11.0), Ink::Accent, LINE);
}

/// The grid and the explanation. They only change when the pointer comes or goes.
fn pointer_stage(p: &Painter, trail: &Trail) {
    let live = trail.live(Canvas::now());
    trail.drawn.set(live);
    let live = ease(live);
    p.faint(0.25 + 0.75 * live, || p.fill(&grid(p), quiet(p)));
    p.faint(1.0 - live, || example(p));
}

fn pointer_moving(p: &Painter, trail: &Trail) {
    let now = Canvas::now();
    let live = ease(trail.live(now));

    // The marks stay where they are instead of moving along with the clock.
    let first = ((now - FADE) / STEP).ceil();
    let marks = (0..(FADE / STEP) as i32).filter_map(|i| {
        let at = (first + f64::from(i)) * STEP;
        let life = 1.0 - (now - at) / FADE;
        trail.at(at).map(|q| (q.0, q.1, 1.4 + 1.6 * life, life))
    });
    p.dots(Ink::Accent, marks);
    p.faint(live, || {
        if let Some(q) = trail.spots.borrow().back() {
            ring(p, q.x, q.y);
        }
        let text = tf!("{} points per second", trail.number(now));
        let small = Type { style: Text::Note, ink: Ink::Text, anchor: 1.0 };
        p.text(&text, p.width - 14.0, p.height - 24.0, small);
    });
}

/// What to do here, and an example of what will be seen: slow at first, then faster.
fn example(p: &Painter) {
    let title = Type { style: Text::Heading, ink: Ink::Text, anchor: 0.0 };
    let (head, note) = (t("Move the pointer here"), t("Wide gaps are fast, narrow gaps are slow."));
    p.text(head, 22.0, p.height / 2.0 - 19.0, title);
    p.text(note, 22.0, p.height / 2.0 + 3.0, Type::small(Ink::Text));
    let left = 22.0 + p.text_size(note, Type::small(Ink::Text)).0 + 36.0;
    let width = (p.width - left - 40.0).clamp(0.0, 280.0);
    let left = p.width - 40.0 - width;
    let at = |s: f64| {
        let x = s * s * (3.0 - 2.0 * s);
        (left + x * width, (0.5 - 0.3 * (x * 5.2 - 0.6).sin()) * p.height)
    };
    p.dots(
        Ink::Accent,
        (0..=26).map(|i| {
            let s = f64::from(i) / 26.0;
            let (x, y) = at(s);
            (x, y, 1.4 + 1.4 * s, 0.3 + 0.7 * s)
        }),
    );
    let (x, y) = at(1.0);
    ring(p, x, y);
}

/// The mouse with lines from its buttons to the places where controls say what they do.
#[derive(Clone)]
pub struct ButtonStage {
    canvas: Canvas,
}

/// Distance of the labels from the middle, and the height of each: right side first.
pub const REACH: f64 = 104.0;
pub const CALLS: [(Button, f64, bool); 4] = [
    (Button::MIDDLE, 60.0, true),
    (Button::RIGHT, 132.0, true),
    (Button::FORWARD, 88.0, false),
    (Button::BACK, 160.0, false),
];

impl ButtonStage {
    /// `used` says which buttons have a mapping of their own.
    pub fn new(used: impl Fn(Button) -> bool + 'static) -> Self {
        let pressed = Rc::new(Cell::new(0_u32));
        let down = pressed.clone();
        let canvas = Canvas::new(t("The mouse from above, with what its buttons do"), 226.0, move |p| {
            button_stage(p, down.get(), &used);
        });
        canvas.on_touch(move |c, e| {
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
    let (x, y, h) = (p.width / 2.0, p.height / 2.0, 186.0);
    mouse(p, x, y, h, Pose { wheel: 0.0, pressed });
    for (b, ly, right) in CALLS {
        let (px, py) = part(b);
        let (px, py) = (x + px * h, y + py * h);
        let side = if right { 1.0 } else { -1.0 };
        let end = (x + side * (REACH - 8.0), ly);
        let ink = if used(b) || pressed & (1 << b.0) != 0 { Ink::Accent } else { Ink::Secondary };
        let line = Shape::new().from(px, py).curve((px + side * 30.0, py), (end.0 - side * 30.0, end.1), end);
        p.stroke(&line, ink, LINE);
        p.fill(&Shape::circle(px, py, 3.0), ink);
        let name = Type::small(Ink::Text).anchored(if right { 0.0 } else { 1.0 });
        p.text(&crate::ui::action::button_title(b), x + side * (REACH + 2.0), ly - 32.0, name);
    }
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
        tr.add(1.0, 0.0, 0.0);
        tr.add(2.0, 10.0, 20.0);
        assert_eq!(tr.at(0.5), None);
        assert_eq!(tr.at(1.5), Some((5.0, 10.0)));
        assert_eq!(tr.at(9.0), None, "nothing is guessed after the last event");
    }

    #[test]
    fn a_later_event_moves_no_mark() {
        let tr = Trail::default();
        let places = [(1.0, 0.0), (1.016, 8.0), (1.033, 30.0), (1.05, 31.0)];
        let mut marks: Vec<(f64, (f64, f64))> = vec![];
        for (time, x) in places {
            tr.add(time, x, 0.0);
            for (at, place) in &marks {
                assert_eq!(tr.at(*at), Some(*place));
            }
            marks =
                (0..60).map(|i| 1.0 + f64::from(i) / 1000.0).filter_map(|t| Some((t, tr.at(t)?))).collect();
        }
        assert!(marks.len() > 40);
    }

    #[test]
    fn coming_back_draws_no_line_across() {
        let tr = Trail::default();
        tr.add(1.0, 0.0, 0.0);
        tr.turn(false, 1.1);
        assert!(tr.live(1.1) > 0.3 && tr.live(1.5) == 0.0);
        tr.add(1.6, 300.0, 0.0);
        assert_eq!(tr.at(1.3), None);
        assert_eq!(tr.speed(1.6), 0.0);
        assert_eq!(tr.live(2.0), 1.0);
    }
}
