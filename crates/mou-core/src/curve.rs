//! The two models of smooth movement.
//!
//! [`Drive`] is for scrolling: the wheel sets a speed, and the page runs on when it stops. [`Flow`] is for
//! gestures: every notch adds a distance that is delivered exactly.
//!
//! Both advance on their own 1 ms grid in real time. Reading them at a display frame never changes them, so
//! the refresh rate cannot influence the path.

use crate::config::{Feel, Smoothing};
use crate::types::{MS, Ns};

/// Parameters of a [`Flow`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    /// Time constant of the start, in ms.
    pub attack: f64,
    /// Time constant of the run-out, in ms.
    pub glide: f64,
    /// 0: abrupt start. 1: the start eases in.
    pub softness: f64,
    /// Below this speed, in px/s, the rest is delivered at constant speed.
    pub landing: f64,
}

const STEP: Ns = MS;
/// Less than this counts as empty.
const EPSILON: f64 = 1e-3;

/// Fractions that move from one stage to the next in one step.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rates {
    ease: f64,
    attack: f64,
    glide: f64,
    landing: f64,
}

impl Rates {
    fn new(c: &Curve) -> Self {
        let share = |tau_ms: f64| if tau_ms < 0.05 { 1.0 } else { 1.0 - (-1.0 / tau_ms).exp() };
        let ease = c.attack * c.softness.clamp(0.0, 1.0) / 2.0;
        Self {
            ease: share(ease),
            attack: share(c.attack - ease),
            glide: share(c.glide),
            landing: c.landing / 1000.0,
        }
    }
}

/// Movement of one axis.
#[derive(Clone, Debug)]
pub struct Flow {
    rates: Rates,
    /// Distance that has not started to move, in two stages for a soft start.
    waiting: [f64; 2],
    moving: f64,
    /// Everything put in so far, minus what a reversal threw away.
    target: f64,
    /// Position one step ago and now. A frame between two steps reads a value in between.
    previous: f64,
    position: f64,
    grid: Ns,
    /// How much of the position was handed out.
    read: f64,
    active: bool,
}

impl Flow {
    pub fn new(curve: Curve) -> Self {
        Self {
            rates: Rates::new(&curve),
            waiting: [0.0; 2],
            moving: 0.0,
            target: 0.0,
            previous: 0.0,
            position: 0.0,
            grid: 0,
            read: 0.0,
            active: false,
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Adds distance at time `t`.
    pub fn push(&mut self, t: Ns, distance: f64) {
        if distance == 0.0 || !distance.is_finite() {
            return;
        }
        if !self.active {
            self.reset(t);
            self.active = true;
        } else {
            self.advance(t);
            let left = self.target - self.position;
            if left * distance < 0.0 {
                // Opposite direction: forget the old movement, including what no frame has shown yet.
                self.reset(t);
                self.active = true;
            }
        }
        self.target += distance;
        self.waiting[0] += distance;
    }

    /// Stops at once and returns what was still to come.
    pub fn finish(&mut self) -> f64 {
        let rest = if self.active { self.target - self.read } else { 0.0 };
        self.active = false;
        rest
    }

    /// Stops at once.
    pub fn stop(&mut self) {
        self.active = false;
    }

    fn reset(&mut self, t: Ns) {
        self.waiting = [0.0; 2];
        self.moving = 0.0;
        self.target = 0.0;
        self.previous = 0.0;
        self.position = 0.0;
        self.read = 0.0;
        self.grid = t;
    }

    /// Runs the model until its grid reaches `t`.
    fn advance(&mut self, t: Ns) {
        // After a very long stall there is nothing left to compute.
        let mut limit = 60_000;
        while self.active && self.grid < t && limit > 0 {
            self.step();
            self.grid += STEP;
            limit -= 1;
        }
    }

    fn step(&mut self) {
        let r = self.rates;
        self.previous = self.position;
        if self.previous == self.target {
            return;
        }
        let eased = self.waiting[0] * r.ease;
        self.waiting[0] -= eased;
        self.waiting[1] += eased;
        let started = self.waiting[1] * r.attack;
        self.waiting[1] -= started;
        self.moving += started;
        if self.waiting[0].abs() + self.waiting[1].abs() < 0.05 {
            self.moving += self.waiting[0] + self.waiting[1];
            self.waiting = [0.0; 2];
        }
        let mut out = self.moving * r.glide;
        if self.waiting == [0.0; 2] && out.abs() < r.landing {
            out = r.landing.min(self.moving.abs()).copysign(self.moving);
        }
        self.moving -= out;
        self.position += out;
        if self.waiting == [0.0; 2] && self.moving.abs() < EPSILON {
            // Rounding must not lose or invent distance.
            self.moving = 0.0;
            self.position = self.target;
        }
    }

    /// The movement since the last call, as seen at time `t`.
    pub fn read(&mut self, t: Ns) -> f64 {
        if !self.active {
            return 0.0;
        }
        self.advance(t);
        let ahead = self.grid.saturating_sub(t).min(STEP) as f64 / STEP as f64;
        let now = self.position + (self.previous - self.position) * ahead;
        let delta = now - self.read;
        self.read = now;
        if now == self.target {
            self.active = false;
        }
        delta
    }
}

/// Scrolling with the character `kind` and these numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub kind: Smoothing,
    pub feel: Feel,
}

/// What makes one [`Smoothing`] different from another, whatever its [`Feel`] says.
struct Character {
    response: f64,
    /// Above 1, slow turning counts less.
    exponent: f64,
    gain: f64,
    /// The part of the speed that is left after a 60th of a second without input.
    keep: f64,
    scale: f64,
}

const fn character(s: Smoothing) -> Character {
    use Smoothing as S;
    let (response, exponent, gain, keep, scale) = match s {
        S::Off | S::EaseInOut => (0.68, 1.06, 0.10, 0.89, 31.0),
        S::EaseIn => (0.34, 1.18, 0.08, 0.93, 24.0),
        S::EaseOut => (0.90, 0.92, 0.08, 0.84, 34.0),
        S::Linear => (0.94, 0.96, 0.04, 0.83, 34.0),
        S::Quadratic => (0.58, 1.12, 0.12, 0.88, 33.0),
        S::Cubic => (0.52, 1.18, 0.14, 0.89, 35.0),
        S::Quartic => (0.46, 1.24, 0.16, 0.90, 37.0),
        S::EaseOutCubic => (0.94, 0.86, 0.08, 0.82, 35.0),
        S::EaseInOutCubic => (0.62, 1.12, 0.12, 0.89, 33.0),
        S::EaseOutQuartic => (0.98, 0.80, 0.08, 0.80, 36.0),
        S::EaseInOutQuartic => (0.56, 1.18, 0.14, 0.90, 34.0),
        S::Smooth => (0.80, 0.98, 0.06, 0.93, 33.0),
        S::Custom => (0.64, 1.00, 0.10, 0.89, 32.0),
    };
    Character { response, exponent, gain, keep, scale }
}

/// The part of a notch that is left at least when it turns a moving page back. Without it, a single notch back
/// would only stop the page, which feels as if it was lost.
const BACK: f64 = 0.85;

/// What one line of a wheel counts, in the units the speeds are made for.
pub const LINE_INPUT: f64 = 36.0;
/// The wheel counts as turning for this long after an event.
const TURNING: Ns = 40 * MS;
/// After a pause this long, the next notch is a new turn. In between it is partly the old one: nobody turns evenly
/// to the millisecond, and a hard limit makes the page jump between fast and slow.
const PAUSE: Ns = 50 * MS;
/// Input this close together adds up to a faster turn; time constant in ms.
const MEMORY: f64 = 50.0;
/// Resistance in px/s. It takes the slow end off the run-out, where a page would only creep.
const DRAG: f64 = 60.0;

/// The numbers of a [`Style`] as the model uses them.
#[derive(Clone, Copy, Debug)]
struct Pace {
    /// Part of the difference to the wanted speed that goes in one step.
    follow: f64,
    /// Part of the speed that one step of the run-out leaves.
    keep: f64,
    scale: f64,
    /// `None`: speed in proportion to the wheel.
    exponent: Option<f64>,
    /// How much a notch adds to a page that is already as fast as the notch would make it, and how much
    /// faster than either of them the page can get.
    push: f64,
    ceiling: f64,
    /// The speed follows the wheel for this long after an event. A little less than [`TURNING`], because
    /// the first moment of the run-out hardly differs from it.
    following: Ns,
}

impl Pace {
    fn new(s: &Style) -> Self {
        let (c, f) = (character(s.kind), &s.feel);
        // The numbers mean fractions per 120th of a second. One step is 1 ms.
        let step = |left: f64, per_second: f64| left.max(0.0).powf(per_second / 1000.0);
        let follow = ((c.response * 0.75 + f.response * 0.8) / 2.0).min(1.0);
        let keep = if f.inertia == 0.0 {
            0.0
        } else {
            let near = ((f.inertia.min(3.0) - 0.65) * 0.05).clamp(-0.08, 0.10);
            let far = (f.inertia - 3.0).max(0.0) * 0.01;
            (c.keep + near + far).clamp(0.72, if far > 0.0 { 0.99 } else { 0.98 })
        };
        let accelerates = f.acceleration > 0.0;
        Self {
            follow: 1.0 - step(1.0 - follow, 120.0),
            keep: step(keep, 60.0),
            scale: c.scale * (0.85 + 0.4 * f.speed) * (1.0 + f.acceleration * c.gain),
            exponent: accelerates.then_some(c.exponent),
            push: (0.06 + 0.06 * f.response + 0.01 * f.acceleration).min(0.16),
            ceiling: (1.01 + 0.08 * c.response + 0.06 * f.response).clamp(1.02, 1.12),
            following: if keep == 0.0 { 36 * MS } else { 28 * MS },
        }
    }

    /// The speed in px/s that input asks for.
    fn speed(&self, input: f64) -> f64 {
        let part = |e: f64| (input.abs() / (input.abs() + 24.0)).powf(e);
        input * self.exponent.map_or(1.0, part) * self.scale
    }
}

/// Speed of one axis: follows the wheel while it turns, then runs out.
#[derive(Clone, Debug)]
pub struct Drive {
    style: Style,
    pace: Pace,
    velocity: f64,
    wanted: f64,
    /// Recent input that fades away, and all input since the wheel last stood still.
    recent: f64,
    total: f64,
    last: Ns,
    /// The speed at which a page without inertia stopped. It goes on with that if the wheel still turns.
    stopped: f64,
    /// Where the page was when the last input came. Frames are drawn ahead of time, so this can be later than
    /// the input, and what follows from the input counts in full from here.
    from: Ns,
    grid: Ns,
    previous: f64,
    position: f64,
    read: f64,
    active: bool,
}

impl Drive {
    pub fn new(style: Style) -> Self {
        Self {
            style,
            pace: Pace::new(&style),
            velocity: 0.0,
            wanted: 0.0,
            recent: 0.0,
            total: 0.0,
            last: 0,
            stopped: 0.0,
            from: 0,
            grid: 0,
            previous: 0.0,
            position: 0.0,
            read: 0.0,
            active: false,
        }
    }

    pub fn set_style(&mut self, style: Style) {
        if self.style != style {
            self.style = style;
            self.pace = Pace::new(&style);
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Whether the wheel still turns. Afterwards the page moves by itself.
    pub fn is_turning(&self, t: Ns) -> bool {
        self.active && t <= self.from + TURNING
    }

    /// Stops at once. The next notch is a new turn.
    pub fn stop(&mut self) {
        *self = Self::new(self.style);
    }

    /// Input at time `t`; [`LINE_INPUT`] is one line.
    pub fn push(&mut self, t: Ns, input: f64) {
        if input == 0.0 || !input.is_finite() {
            return;
        }
        let mut input = input;
        if self.active {
            self.advance(t);
        }
        let against = self.active && self.velocity * input < 0.0;
        if against {
            // Turning back stops the page. It takes a part of the notch, and the rest moves the page back.
            let asked = self.pace.speed(input).abs();
            input *= (1.0 - self.velocity.abs() / asked).max(BACK);
        }
        if against || self.recent * input < 0.0 {
            self.stop();
        }
        if !self.active {
            // The page can stand still between two notches of one turn.
            let Self { recent, total, last, stopped, .. } = *self;
            *self = Self { grid: t, active: true, recent, total, last, stopped, ..Self::new(self.style) };
        }
        let pause = t.saturating_sub(self.last);
        // 1 while the wheel turns, 0 for a new turn.
        let same = 1.0 - (pause.saturating_sub(TURNING) as f64 / (PAUSE - TURNING) as f64).min(1.0);
        self.recent *= same * (-(pause as f64) / (MEMORY * MS as f64)).exp();
        self.total *= same;
        if self.velocity == 0.0 {
            self.velocity = self.stopped * same;
        }
        self.recent += input;
        self.total += input;
        // Many small events in a row are one fast turn, but never more than the wheel has said.
        let sum = (self.recent.abs() * 4.0 / 3.0).min(self.total.abs()).max(input.abs()).copysign(input);
        let asked = self.pace.speed(sum);
        let new = if self.velocity == 0.0 { asked } else { self.keep_up(asked) };
        self.wanted = new + (asked - new) * same;
        self.last = t;
        self.from = self.grid.max(t);
    }

    /// The speed after a notch that arrives while the page runs out: the faster it still is, the less the
    /// notch changes, so slow turning gives an even movement instead of jerks.
    fn keep_up(&self, asked: f64) -> f64 {
        let (now, asked_size) = (self.velocity.abs(), asked.abs());
        let carried = (now + asked_size * self.pace.push).min(now.max(asked_size) * self.pace.ceiling);
        let slow = (1.0 - now / asked_size / 0.75).max(0.0).powf(0.8);
        (carried + (asked_size - carried) * slow).copysign(asked)
    }

    fn advance(&mut self, t: Ns) {
        let mut limit = 60_000;
        while self.active && self.grid < t && limit > 0 {
            self.step();
            self.grid += STEP;
            limit -= 1;
        }
    }

    fn step(&mut self) {
        self.previous = self.position;
        let turning = self.grid <= self.from + self.pace.following;
        let speed = if turning {
            self.velocity += (self.wanted - self.velocity) * self.pace.follow;
            self.velocity
        } else {
            if self.pace.keep == 0.0 && self.velocity != 0.0 {
                self.stopped = self.velocity;
            }
            self.velocity *= self.pace.keep;
            if self.velocity.abs() <= DRAG {
                // The rest of the last pixel, so that the end does not depend on the frames.
                self.velocity = 0.0;
                self.active = self.read != self.position;
            }
            self.velocity - DRAG.min(self.velocity.abs()).copysign(self.velocity)
        };
        self.position += speed / 1000.0;
    }

    /// The movement since the last call, as seen at time `t`.
    pub fn read(&mut self, t: Ns) -> f64 {
        if !self.active {
            return 0.0;
        }
        self.advance(t);
        let ahead = self.grid.saturating_sub(t).min(STEP) as f64 / STEP as f64;
        let now = self.position + (self.previous - self.position) * ahead;
        let delta = now - self.read;
        self.read = now;
        delta
    }
}

/// Turns fractional movement into whole units without losing the rest.
#[derive(Clone, Copy, Debug, Default)]
pub struct Carry(f64);

impl Carry {
    pub fn take(&mut self, amount: f64) -> i64 {
        if self.0 * amount < 0.0 {
            self.0 = 0.0;
        }
        self.0 += amount;
        // Many fractions can add up to just below a whole number.
        let whole = (self.0 + 1e-6_f64.copysign(self.0)).trunc();
        self.0 -= whole;
        whole as i64
    }
}

/// Speed-dependent distance: follows how fast notches arrive.
#[derive(Clone, Copy, Debug, Default)]
pub struct NotchRate {
    last: Option<(Ns, f64)>,
    rate: f64,
}

impl NotchRate {
    /// Notches per second, smoothed. A pause or a change of direction starts over.
    pub fn update(&mut self, t: Ns, notches: f64) -> f64 {
        let previous = self.last.replace((t, notches.signum()));
        self.rate = match previous {
            Some((t0, sign)) if sign == notches.signum() && t.saturating_sub(t0) < 250 * MS => {
                let dt = (t.saturating_sub(t0).max(4 * MS)) as f64 / 1e9;
                self.rate + 0.4 * (notches.abs() / dt - self.rate)
            }
            _ => 0.0,
        };
        self.rate
    }
}

/// How much farther a notch goes at this rate. With `acceleration` 0 it is always 1.
pub fn acceleration_gain(acceleration: f64, rate: f64) -> f64 {
    1.0 + acceleration * ((rate - 6.0) / 18.0).clamp(0.0, 3.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::SEC;

    const fn curve(attack: f64, glide: f64, softness: f64, landing: f64) -> Curve {
        Curve { attack, glide, softness, landing }
    }

    const SOFT: Curve = curve(60.0, 280.0, 0.8, 30.0);
    const LONG: Curve = curve(45.0, 520.0, 0.5, 20.0);
    const MIDDLE: Curve = curve(35.0, 160.0, 0.5, 40.0);

    fn all() -> impl Iterator<Item = Curve> {
        [curve(12.0, 110.0, 0.0, 60.0), curve(20.0, 70.0, 0.2, 60.0), MIDDLE, SOFT, LONG].into_iter()
    }

    /// Plays notches and reads at `hz`. Returns the position at every frame.
    fn play(c: Curve, notches: &[(Ns, f64)], hz: f64, until: Ns) -> Vec<(Ns, f64)> {
        let mut flow = Flow::new(c);
        let mut out = Vec::new();
        let (mut next, mut pos, mut n) = (0, 0.0, 1);
        loop {
            let t = (n as f64 / hz * 1e9) as Ns;
            if t > until {
                return out;
            }
            while next < notches.len() && notches[next].0 <= t {
                flow.push(notches[next].0, notches[next].1);
                next += 1;
            }
            pos += flow.read(t);
            out.push((t, pos));
            n += 1;
        }
    }

    const BURST: [(Ns, f64); 5] =
        [(3 * MS, 48.0), (41 * MS, 48.0), (77 * MS, 48.0), (103 * MS, 48.0), (400 * MS, 48.0)];

    #[test]
    fn total_distance_is_exact_at_any_refresh_rate() {
        for c in all() {
            for hz in [24.0, 60.0, 75.0, 120.0, 144.0, 240.0] {
                let end = play(c, &BURST, hz, 12 * SEC).last().unwrap().1;
                assert!((end - 240.0).abs() < 1e-6, "{c:?} {hz} {end}");
            }
        }
    }

    #[test]
    fn the_path_does_not_depend_on_the_refresh_rate() {
        for c in all() {
            let slow = play(c, &BURST, 60.0, 3 * SEC);
            let fast = play(c, &BURST, 120.0, 3 * SEC);
            for (i, (t, p)) in slow.iter().enumerate() {
                let (t2, p2) = fast[i * 2 + 1];
                assert!(t.abs_diff(t2) < 10 && (p - p2).abs() < 1e-3, "{c:?} at {t}: {p} and {p2}");
            }
        }
    }

    #[test]
    fn irregular_frames_give_the_same_path() {
        let c = SOFT;
        let mut steady = Flow::new(c);
        let mut jittery = Flow::new(c);
        steady.push(0, 100.0);
        jittery.push(0, 100.0);
        let mut p = 0.0;
        for i in 1..40 {
            p += jittery.read(i * 8 * MS + (i * 7919 % 5) * MS / 2);
        }
        p += jittery.read(400 * MS);
        assert!((p - steady.read(400 * MS)).abs() < 1e-6);
    }

    #[test]
    fn reversal_is_immediate_and_does_not_drift() {
        for c in all() {
            let mut f = Flow::new(c);
            for i in 0..6 {
                f.push(i * 20 * MS, 80.0);
            }
            assert!(f.read(120 * MS) > 0.0);
            f.push(121 * MS, -48.0);
            let mut total = 0.0;
            for t in (128..12_000).step_by(8) {
                let d = f.read(t * MS);
                assert!(d <= 0.0, "{c:?} drifted by {d} at {t} ms");
                total += d;
            }
            assert!((total + 48.0).abs() < 1e-6, "{c:?} {total}");
        }
    }

    #[test]
    fn movement_ends_and_never_goes_backwards() {
        for c in all() {
            let path = play(c, &[(0, 48.0)], 120.0, 10 * SEC);
            assert!(path.windows(2).all(|w| w[1].1 >= w[0].1 - 1e-9));
            let done = path.iter().find(|p| p.1 == 48.0).expect("reaches the end").0;
            assert!(done < 1600 * MS, "{c:?} took {} ms", done / MS);
        }
    }

    #[test]
    fn steady_scrolling_has_steady_speed() {
        // A notch every 25 ms for 2 s: once it runs, frames should be of similar size.
        let notches: Vec<_> = (0..80).map(|i| (i * 25 * MS, 48.0)).collect();
        let path = play(MIDDLE, &notches, 120.0, 1900 * MS);
        let d: Vec<f64> = path.windows(2).skip(120).map(|w| w[1].1 - w[0].1).collect();
        let (min, max) = d.iter().fold((f64::MAX, 0.0_f64), |(a, b), &x| (a.min(x), b.max(x)));
        assert!(max / min < 1.25, "{min} to {max}");
    }

    #[test]
    fn a_long_stall_catches_up_without_overshoot() {
        let mut f = Flow::new(LONG);
        f.push(0, 100.0);
        assert!((f.read(3600 * SEC) - 100.0).abs() < 1e-6);
        assert!(!f.is_active());
    }

    // ---- drive ----

    fn styles() -> impl Iterator<Item = Style> {
        Smoothing::ALL.iter().map(|&kind| Style { kind, feel: kind.feel() })
    }

    /// Plays lines of a wheel and returns the position at every frame of three seconds.
    fn turn(style: Style, lines: &[(Ns, f64)], hz: u64) -> Vec<f64> {
        let mut d = Drive::new(style);
        let (mut next, mut pos) = (0, 0.0);
        (1..=hz * 3)
            .map(|n| {
                let t = SEC + n * SEC / hz;
                while next < lines.len() && SEC + lines[next].0 <= t {
                    d.push(SEC + lines[next].0, lines[next].1 * LINE_INPUT);
                    next += 1;
                }
                pos += d.read(t);
                pos
            })
            .collect()
    }

    /// Reference distances for some turns of the wheel. This is the feeling that people have chosen; whoever changes
    /// the model must not lose it by accident.
    #[test]
    fn scrolling_keeps_its_feel() {
        let own = |kind, n| Style { kind, feel: Feel { response: n, speed: n, acceleration: n, inertia: n } };
        let preset = |kind: Smoothing| Style { kind, feel: kind.feel() };
        let slow: Vec<_> = (0..10).map(|i| (i * 100 * MS, 1.0)).collect();
        let fast: Vec<_> = (0..20).map(|i| (i * 20 * MS, 4.0)).collect();
        for (style, want) in [
            (preset(Smoothing::EaseInOut), [108.0, 1015.0, 533.0, 11234.0]),
            (preset(Smoothing::EaseIn), [86.0, 1041.0, 389.0, 10316.0]),
            (preset(Smoothing::Linear), [77.0, 679.0, 514.0, 10053.0]),
            (preset(Smoothing::Quartic), [134.0, 1338.0, 649.0, 15479.0]),
            (preset(Smoothing::EaseOutQuartic), [88.0, 689.0, 614.0, 11163.0]),
            (preset(Smoothing::Smooth), [214.0, 1952.0, 730.0, 14411.0]),
            (own(Smoothing::Smooth, 0.13), [64.0, 647.0, 343.0, 7908.0]),
        ] {
            for (lines, want) in [&[(0, 1.0)][..], &[(0, 5.0)], &slow, &fast].into_iter().zip(want) {
                let got = *turn(style, lines, 120).last().unwrap();
                assert!((got / want - 1.0).abs() < 0.09, "{style:?}: {got} instead of {want}");
            }
        }
    }

    /// Nobody turns a wheel evenly to the millisecond, so a slightly longer pause must not change much.
    #[test]
    fn a_slightly_slower_turn_is_only_slightly_shorter() {
        let own = Feel { response: 0.13, speed: 0.13, acceleration: 0.13, inertia: 0.13 };
        let short = |s: Style| Style { feel: Feel { inertia: 0.0, ..s.feel }, ..s };
        let mine = Style { kind: Smoothing::Custom, feel: own };
        let way = |s: Style, gap: u64| {
            let lines: Vec<_> = (0..12).map(|i| (i * gap * MS, 1.0)).collect();
            *turn(s, &lines, 120).last().unwrap()
        };
        for s in styles().chain([mine]).flat_map(|s| [s, short(s)]) {
            let ways: Vec<f64> = (34..=60).map(|gap| way(s, gap)).collect();
            for (i, w) in ways.windows(2).enumerate() {
                assert!(w[1] > w[0] * 0.72, "{s:?}: {} px at {} ms, then {}", w[0], i + 34, w[1]);
            }
        }
        // Reference distances for a notch, as above.
        for (gap, want) in [(38, 75.5), (42, 59.5), (44, 60.5), (46, 41.8), (55, 21.5)] {
            let got = way(mine, gap) / 12.0;
            assert!((got / want - 1.0).abs() < 0.25, "{gap} ms: {got} instead of {want}");
        }
    }

    #[test]
    fn scrolling_does_not_depend_on_the_refresh_rate() {
        let lines = [(3 * MS, 1.0), (41 * MS, 3.0), (77 * MS, 5.0), (130 * MS, 2.0), (400 * MS, 1.0)];
        for s in styles() {
            let (slow, fast) = (turn(s, &lines, 60), turn(s, &lines, 120));
            for (i, p) in slow.iter().enumerate() {
                assert!((p - fast[i * 2 + 1]).abs() < 0.1, "{s:?} at frame {i}: {p} and {}", fast[i * 2 + 1]);
            }
        }
    }

    #[test]
    fn turning_back_never_drifts_on() {
        for s in styles() {
            let mut d = Drive::new(s);
            (0..6).for_each(|i| d.push(i * 20 * MS, 2.0 * LINE_INPUT));
            assert!(d.read(120 * MS) > 0.0);
            // Even a single notch moves the page back.
            d.push(121 * MS, -LINE_INPUT);
            let back: Vec<f64> = (122..400).map(|t| d.read(t * MS)).collect();
            assert!(back.iter().all(|d| *d <= 0.0), "{s:?}");
            assert!(back.iter().sum::<f64>() < -30.0, "{s:?}: {}", back.iter().sum::<f64>());
            d.push(401 * MS, -3.0 * LINE_INPUT);
            assert!((402..700).map(|t| d.read(t * MS)).sum::<f64>() < -50.0);
        }
    }

    #[test]
    fn turning_back_keeps_its_feel() {
        let own = Feel { response: 0.13, speed: 0.13, acceleration: 0.13, inertia: 0.13 };
        let even = |n: u64, gap: u64, lines: f64| (0..n).map(move |i| (i * gap * MS, lines));
        // Pixels forward and back, references as above.
        for (kind, feel, want) in [
            (Smoothing::EaseInOut, None, [(327.0, 95.0), (341.0, 298.0), (150.0, 116.0)]),
            (Smoothing::Smooth, Some(own), [(224.0, 27.0), (223.0, 130.0), (94.0, 73.0)]),
        ] {
            let style = Style { kind, feel: feel.unwrap_or(kind.feel()) };
            let turns: [Vec<_>; 3] = [
                even(5, 30, 1.0).chain([(150 * MS, -1.0)]).collect(),
                even(3, 30, 2.0).chain([(90 * MS, -2.0)]).collect(),
                even(3, 100, 1.0).chain([(300 * MS, -1.0), (400 * MS, -1.0)]).collect(),
            ];
            for (lines, want) in turns.iter().zip(want) {
                let path = turn(style, lines, 120);
                let top = path.iter().copied().fold(0.0, f64::max);
                let back = top - path.last().unwrap();
                assert!((top / want.0 - 1.0).abs() < 0.2 && (back - want.1).abs() < 70.0);
            }
        }
    }

    /// macOS asks for a frame before it is shown, so notches arrive in time that has already been drawn.
    #[test]
    fn frames_drawn_ahead_do_not_shorten_the_way() {
        for (kind, gap) in Smoothing::ALL.iter().flat_map(|k| [30, 50, 80].map(|g| (*k, g * MS))) {
            let style = Style { kind, feel: kind.feel() };
            let notches: Vec<_> = (0..12).map(|i| SEC + i * gap).collect();
            let mut plain = Drive::new(style);
            notches.iter().for_each(|t| plain.push(*t, LINE_INPUT));
            let want = plain.read(20 * SEC);
            for (hz, ahead) in [(60, 16), (60, 30), (120, 8), (120, 16)] {
                let (mut d, mut next, mut pos) = (Drive::new(style), 0, 0.0);
                for n in 0..hz * 10 {
                    let now = SEC + n * SEC / hz + 3 * MS;
                    while next < notches.len() && notches[next] <= now {
                        d.push(notches[next], LINE_INPUT);
                        next += 1;
                    }
                    pos += d.read(now + ahead * MS);
                    // Apps must not be told that the fingers left while the wheel turns evenly.
                    // After the first notch they may: nothing has been drawn ahead yet when it comes.
                    let turning = next > 1 && next < notches.len() && gap <= 30 * MS && ahead <= 16;
                    assert!(!turning || d.is_turning(now + ahead * MS), "{kind:?}, {hz} Hz, {ahead} ms");
                }
                let share = pos / want;
                assert!(
                    (share - 1.0).abs() < 0.05,
                    "{kind:?}, {} ms, {hz} Hz, {ahead} ms: {share}",
                    gap / MS
                );
            }
        }
    }

    #[test]
    fn scrolling_ends() {
        let most = Feel { response: 2.0, speed: 8.0, acceleration: 8.0, inertia: 8.0 };
        for feel in [Smoothing::Smooth.feel(), most, Feel { inertia: 0.0, ..most }] {
            let mut d = Drive::new(Style { kind: Smoothing::Smooth, feel });
            (0..50).for_each(|i| d.push(i * 10 * MS, 20.0 * LINE_INPUT));
            let end = (1..4000).find(|i| {
                d.read(i * 8 * MS);
                !d.is_active()
            });
            assert!(end.is_some_and(|e| e * 8 < 20_000), "{feel:?} takes {end:?} frames");
        }
    }

    #[test]
    fn carry_keeps_the_rest() {
        let mut c = Carry::default();
        assert_eq!((0..100).map(|_| c.take(0.37)).sum::<i64>(), 37);
        let mut c = Carry::default();
        c.take(0.9);
        assert_eq!(c.take(-1.0), -1, "a rest from the other direction must not swallow movement");
    }

    #[test]
    fn acceleration_zero_is_constant_distance() {
        for rate in [0.0, 5.0, 50.0, 500.0] {
            assert_eq!(acceleration_gain(0.0, rate), 1.0);
            assert!(acceleration_gain(1.0, rate) >= 1.0);
        }
        let mut r = NotchRate::default();
        let slow = (0..10).map(|i| r.update(i * 200 * MS, 1.0)).last().unwrap();
        let mut r = NotchRate::default();
        let fast = (0..10).map(|i| r.update(i * 20 * MS, 1.0)).last().unwrap();
        assert!(slow < 6.0 && fast > 40.0, "{slow} {fast}");
        assert_eq!(r.update(200 * MS, -1.0), 0.0);
    }
}
