//! The wheel: mappings, modifier keys, direction, distance, and the smooth curve.

use super::{AxisDelta, AxisOut, Effect, Engine, Event, Phase, ScrollOut, Verdict, WheelInput, touch_step};
use crate::action::{Action, Command, Distance, Touch};
use crate::config::{Mapping, ModifierAction};
use crate::curve::{Carry, Curve, Drive, Flow, LINE_INPUT, NotchRate, acceleration_gain};
use crate::resolve::Axis;
use crate::trigger::{Input, Trigger};
use crate::types::{DeviceId, Dir, MS, Mods, Ns};
use crate::wheel::WheelObserver;

/// CoreGraphics converts between lines and points with this factor.
pub(super) const POINTS_PER_LINE: f64 = 10.0;
/// Pixel input that counts as one notch for actions.
const STEP_POINTS: f64 = 32.0;
/// Actions like "next space" run at most this often from the wheel.
const ACTION_PAUSE: Ns = 200 * MS;
/// A pinch or rotation ends after this time without input. Its movement takes less.
const TOUCH_END: Ns = 200 * MS;
/// One notch of a pinch or rotation, in the pixels the curve is made for.
const TOUCH_NOTCH: f64 = 60.0;
/// Short, because a picture has to stop where the wheel does.
const TOUCH_CURVE: Curve = Curve { attack: 10.0, glide: 35.0, softness: 0.0, landing: 60.0 };

/// A pinch or rotation that goes on. The display frames spread every notch, as fingers would.
#[derive(Debug)]
struct Fingers {
    kind: Touch,
    flow: Flow,
    end: Ns,
}

impl Fingers {
    fn effect(&self, phase: Phase, distance: f64) -> Effect {
        Effect::Touch { kind: self.kind, phase, amount: distance * touch_step(self.kind) / TOUCH_NOTCH }
    }

    /// Delivers what is left, so that a notch always counts in full, and lets go.
    fn lift(mut self, effects: &mut Vec<Effect>) {
        let rest = self.flow.finish();
        if rest != 0.0 {
            effects.push(self.effect(Phase::Changed, rest));
        }
        effects.push(self.effect(Phase::Ended, 0.0));
    }
}

/// Collects fractional pixels of both axes into scroll events.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PixelOut {
    points: [Carry; 2],
    lines: [Carry; 2],
}

impl PixelOut {
    fn axis(&mut self, i: usize, px: f64) -> AxisOut {
        let exact = px / POINTS_PER_LINE;
        AxisOut { points: self.points[i].take(px), lines: self.lines[i].take(exact), exact }
    }

    /// `None` if there is not a whole pixel to report yet.
    pub(super) fn take(&mut self, v: f64, h: f64, mods: Mods) -> Option<ScrollOut> {
        let (vertical, horizontal) = (self.axis(0, v), self.axis(1, h));
        (vertical.points != 0 || horizontal.points != 0).then_some(ScrollOut {
            vertical,
            horizontal,
            continuous: true,
            phase: None,
            momentum: false,
            mods,
        })
    }
}

#[derive(Debug, Default)]
pub(super) struct WheelState {
    pub(super) observer: WheelObserver,
    rate: [NotchRate; 2],
    drive: [Option<Drive>; 2],
    smooth: PixelOut,
    /// For events that are changed in place.
    points: [Carry; 2],
    lines: [Carry; 2],
    /// Rest of a notch, for actions.
    steps: f64,
    last_dir: Option<Dir>,
    last_action: Option<Ns>,
    fingers: Option<Fingers>,
    mods: Mods,
    elastic: bool,
    series: Series,
}

/// What apps have been told about a movement with phases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Series {
    #[default]
    Closed,
    /// The wheel moves the page, like fingers.
    Turning,
    Momentum,
}

impl WheelState {
    fn drives(&self) -> bool {
        self.drive.iter().flatten().any(Drive::is_active)
    }

    pub(super) fn is_moving(&self) -> bool {
        self.series != Series::Closed
            || self.fingers.as_ref().is_some_and(|f| f.flow.is_active())
            || self.drives()
    }
}

/// What the modifier keys make of a wheel event.
struct Modified {
    mods: Mods,
    speed: f64,
    switch: bool,
    /// 1, or -1 when reversed. 0 if off.
    zoom: f64,
    touch: Option<(Touch, f64)>,
}

impl WheelInput {
    fn physical_sign(&self) -> f64 {
        if self.flipped { -1.0 } else { 1.0 }
    }

    fn movement(&self) -> ([f64; 2], Option<Dir>) {
        let v = count(self.vertical, self.continuous);
        let h = count(self.horizontal, self.continuous);
        let sign = self.physical_sign();
        ([v, h], Dir::of_wheel(v * sign, h * sign))
    }

    /// The direction the finger moved, shared by recording and matching a wheel trigger.
    pub fn mapping_direction(&self) -> Option<Dir> {
        self.movement().1
    }
}

impl Engine {
    pub(super) fn wheel(&mut self, ev: &Event, w: WheelInput) -> Verdict {
        let set = self.settings(ev.device);
        if w.fingers {
            // The hand is on the trackpad now. What the wheel of a mouse left behind must not mix with it.
            self.stop_flows(None);
            self.end_touches(ev.t, true);
            if self.auto.as_ref().is_some_and(super::buttons::Auto::is_running) {
                self.stop_auto();
            }
        }
        if w.gesture {
            // From a trackpad: keep it as it is, except for direction and speed.
            let (v, h) = (&set.vertical, &set.horizontal);
            let factor = |a: &Axis| a.speed * if a.reverse { -1.0 } else { 1.0 };
            let (kv, kh) = (factor(v), factor(h));
            if (kv, kh) == (1.0, 1.0) {
                return Verdict::Pass;
            }
            let state = self.wheels.entry(ev.device).or_default();
            return Verdict::Scroll(ScrollOut {
                vertical: state.scaled(0, w.vertical, kv),
                horizontal: state.scaled(1, w.horizontal, kh),
                continuous: w.continuous,
                phase: None,
                momentum: false,
                mods: ev.mods,
            });
        }

        if self.auto.as_ref().is_some_and(super::buttons::Auto::is_running) {
            self.stop_auto();
        }
        let (notches, dir) = w.movement();
        if let Some(id) = ev.device
            && w.vertical.notches != 0.0
        {
            let found = self.wheels.entry(ev.device).or_default().observer.observe(ev.t, w.vertical.notches);
            if let Some(kind) = found {
                self.effects.push(Effect::WheelDetected { device: id, kind });
            }
        }

        // 1. Actions mapped to the wheel.
        if let Some(dir) = dir {
            let held = self.held_buttons(ev.device);
            let mapping = set
                .mappings
                .iter()
                .filter(|m| {
                    m.trigger.input == Input::Wheel(dir)
                        && m.trigger.mods == ev.mods
                        && m.trigger.hold.iter().all(|b| held.contains(b))
                })
                .max_by_key(|m| m.trigger.hold.len());
            if let Some(Mapping { trigger, action: Some(action), .. }) = mapping {
                let amount = notches[0].abs().max(notches[1].abs());
                self.use_up(ev.device, &trigger.hold);
                self.acting = ev.device;
                if let Action::Command(c) = action
                    && let Some((kind, sign)) = c.touch()
                {
                    self.touch(ev.device, kind, sign * amount);
                } else {
                    self.wheel_action(ev, dir, amount, action, Some(trigger));
                }
                return Verdict::Drop;
            }
        }

        // 2. Modifier keys.
        let m = modified(&set.modifiers, ev.mods);
        if m.zoom != 0.0 || m.touch.is_some() {
            let up = if notches[0] != 0.0 { notches[0] } else { notches[1] } * w.physical_sign();
            if let Some((kind, sign)) = m.touch {
                self.touch(ev.device, kind, up * m.speed * sign);
            } else if let Some(dir) = Dir::of_wheel(up * m.zoom, 0.0) {
                let command = if dir == Dir::Up { Command::ZoomIn } else { Command::ZoomOut };
                self.wheel_action(ev, dir, up.abs(), &Action::Command(command), None);
            }
            return Verdict::Drop;
        }
        let (input, notches) = if m.switch {
            ([w.horizontal, w.vertical], [notches[1], notches[0]])
        } else {
            ([w.vertical, w.horizontal], notches)
        };

        // 3. Direction, distance, and curve.
        let axes = [&set.vertical, &set.horizontal];
        // With Shift, AppKit turns a vertical wheel sideways, but not if the event counts in pixels. Whoever
        // makes pixels of it has to turn it as well.
        let sideways = m.mods.has(Mods::SHIFT) && !w.continuous && input[0] != AxisDelta::default();
        match input.map(|d| d != AxisDelta::default()) {
            _ if sideways => self.leave_axis(ev.device, 0, axes[0].smooth.is_some()),
            [true, false] => self.leave_axis(ev.device, 1, axes[0].smooth.is_some()),
            [false, true] => self.leave_axis(ev.device, 0, axes[1].smooth.is_some()),
            _ => {}
        }
        let untouched = (0..2).all(|i| axes[i].is_neutral() || input[i] == AxisDelta::default());
        if untouched && !m.switch && m.speed == 1.0 && m.mods == ev.mods {
            return Verdict::Pass;
        }
        let state = self.wheels.entry(ev.device).or_default();
        let mut out = [AxisOut::default(); 2];
        let mut continuous = w.continuous;
        let mut in_place = false;
        for i in 0..2 {
            if input[i] == AxisDelta::default() || (sideways && i == 1) {
                continue;
            }
            let a = axes[i];
            if let Some(style) = a.smooth {
                let sign = if a.reverse { -1.0 } else { 1.0 };
                let amount = if w.continuous { input[i].points } else { input[i].whole_lines() * LINE_INPUT };
                let to = if sideways { 1 } else { i };
                let drive = state.drive[to].get_or_insert_with(|| Drive::new(style));
                drive.set_style(style);
                drive.push(ev.t, amount * m.speed * sign);
                state.mods = m.mods;
                state.elastic = set.elastic;
                continue;
            }
            let rate = state.rate[i].update(ev.t, notches[i]);
            let gain = a.speed
                * m.speed
                * acceleration_gain(a.acceleration, rate)
                * if a.reverse { -1.0 } else { 1.0 };
            in_place = true;
            out[i] = match a.distance {
                Distance::System if w.continuous => state.scaled(i, input[i], gain),
                Distance::System => {
                    // Even the slowest notch has a whole line, which some programs read.
                    let (exact, whole) = (input[i].lines, input[i].whole_lines());
                    let lines = if exact.abs() > whole.abs() { exact } else { whole };
                    let lines = state.lines[i].take(lines * gain);
                    AxisOut { lines, ..state.exact(i, input[i], gain) }
                }
                Distance::Lines(n) => {
                    let lines = notches[i] * n * gain;
                    AxisOut {
                        lines: state.lines[i].take(lines),
                        points: state.points[i].take(lines * POINTS_PER_LINE),
                        exact: lines,
                    }
                }
                Distance::Pixels(n) => {
                    continuous = true;
                    let px = notches[i] * n * gain;
                    AxisOut {
                        lines: state.lines[i].take(px / POINTS_PER_LINE),
                        points: state.points[i].take(px),
                        exact: px / POINTS_PER_LINE,
                    }
                }
            };
        }
        if in_place {
            let out = ScrollOut {
                vertical: out[0],
                horizontal: out[1],
                continuous,
                phase: None,
                momentum: false,
                mods: m.mods,
            };
            Verdict::Scroll(if sideways && continuous { out.sideways() } else { out })
        } else {
            Verdict::Drop
        }
    }

    fn held_buttons(&self, device: Option<DeviceId>) -> Vec<crate::types::Button> {
        if self.presses.is_empty() { Vec::new() } else { self.held(device, &[]) }
    }

    /// Runs an action once per notch, or with pauses if it is not meant to be repeated quickly.
    fn wheel_action(
        &mut self,
        ev: &Event,
        dir: Dir,
        amount: f64,
        action: &Action,
        trigger: Option<&Trigger>,
    ) {
        let state = self.wheels.entry(ev.device).or_default();
        if state.last_dir != Some(dir) {
            state.steps = 0.0;
        }
        state.last_dir = Some(dir);
        state.steps += amount;
        let mut steps = (state.steps + 1e-6).floor();
        if steps < 1.0 {
            return;
        }
        state.steps -= steps;
        if !action.repeatable() {
            let early = state.last_action.is_some_and(|l| ev.t.saturating_sub(l) < ACTION_PAUSE);
            if early {
                return;
            }
            steps = 1.0;
        }
        state.last_action = Some(ev.t);
        for _ in 0..(steps as u32).min(10) {
            match (action, trigger) {
                (Action::Command(c @ (Command::NextApp | Command::PreviousApp)), Some(t)) => {
                    self.switch_apps(ev, t, *c == Command::NextApp);
                }
                _ => self.perform(action, ev.pos, 1),
            }
        }
    }

    /// Moves two imaginary fingers by some notches.
    pub(super) fn touch(&mut self, device: Option<DeviceId>, kind: Touch, notches: f64) {
        let state = self.wheels.entry(device).or_default();
        if let Some(other) = state.fingers.take_if(|f| f.kind != kind) {
            other.lift(&mut self.effects);
        }
        let end = self.now + TOUCH_END;
        let f = state.fingers.get_or_insert_with(|| {
            let f = Fingers { kind, flow: Flow::new(TOUCH_CURVE), end };
            self.effects.push(f.effect(Phase::Began, 0.0));
            f
        });
        f.end = end;
        f.flow.push(self.now, notches * TOUCH_NOTCH);
    }

    pub(super) fn touch_deadline(&self) -> Option<Ns> {
        self.wheels.values().filter_map(|w| w.fingers.as_ref().map(|f| f.end)).min()
    }

    pub(super) fn end_touches(&mut self, t: Ns, now: bool) {
        for w in self.wheels.values_mut() {
            if let Some(f) = w.fingers.take_if(|f| now || f.end <= t) {
                f.lift(&mut self.effects);
            }
        }
    }

    /// Stops gliding, for one device or for all.
    pub(super) fn stop_flows(&mut self, device: Option<DeviceId>) {
        for (id, w) in &mut self.wheels {
            if device.is_some() && *id != device {
                continue;
            }
            w.drive.iter_mut().flatten().for_each(Drive::stop);
            self.effects.extend(w.close());
        }
    }

    /// The wheel turns the other way now: what is left on axis `i` would move the page diagonally.
    fn leave_axis(&mut self, device: Option<DeviceId>, i: usize, goes_on: bool) {
        let Some(w) = self.wheels.get_mut(&device) else { return };
        let Some(d) = w.drive[i].as_mut().filter(|d| d.is_active()) else { return };
        d.stop();
        (w.smooth.points[i], w.smooth.lines[i]) = Default::default();
        if !goes_on && !w.drives() {
            self.effects.extend(w.close());
        }
    }

    /// Produces the scrolling for a display frame shown at `t`.
    pub fn on_frame(&mut self, t: Ns) {
        self.auto_frame(t);
        for w in self.wheels.values_mut() {
            if !w.is_moving() {
                continue;
            }
            if let Some(f) = &mut w.fingers {
                let distance = f.flow.read(t);
                if distance != 0.0 {
                    let e = f.effect(Phase::Changed, distance);
                    self.effects.push(e);
                }
            }
            let turning = w.drive.iter().flatten().any(|d| d.is_turning(t));
            let [v, h] = w.drive.each_mut().map(|d| d.as_mut().map_or(0.0, |d| d.read(t)));
            let out = w.smooth.take(v, h, w.mods);
            if !w.elastic {
                self.effects.extend(out.map(Effect::Scroll));
                continue;
            }
            // Fingers and momentum are two movements for an app. It lets the page spring back in the second.
            if turning != (w.series == Series::Turning) {
                self.effects.extend(w.close());
            }
            if let Some(mut s) = out {
                let now = if turning { Series::Turning } else { Series::Momentum };
                s.momentum = !turning;
                s.phase = Some(if w.series == now { Phase::Changed } else { Phase::Began });
                w.series = now;
                self.effects.push(Effect::Scroll(s));
            }
            if !w.drives() {
                self.effects.extend(w.close());
            }
        }
    }
}

impl ScrollOut {
    /// What AppKit makes of a vertical wheel while Shift is down, if the event counts in lines.
    #[must_use]
    pub fn sideways(self) -> Self {
        Self { vertical: AxisOut::default(), horizontal: self.vertical, ..self }
    }
}

impl WheelState {
    /// Ends the movement that apps know about.
    fn close(&mut self) -> Option<Effect> {
        let before = std::mem::take(&mut self.series);
        (before != Series::Closed).then(|| {
            Effect::Scroll(ScrollOut {
                vertical: AxisOut::default(),
                horizontal: AxisOut::default(),
                continuous: true,
                phase: Some(Phase::Ended),
                momentum: before == Series::Momentum,
                mods: self.mods,
            })
        })
    }
}

impl WheelState {
    fn scaled(&mut self, i: usize, d: AxisDelta, k: f64) -> AxisOut {
        AxisOut { lines: self.lines[i].take(d.lines * k), ..self.exact(i, d, k) }
    }

    /// Without the whole lines.
    fn exact(&mut self, i: usize, d: AxisDelta, k: f64) -> AxisOut {
        AxisOut { lines: 0, points: self.points[i].take(d.points * k), exact: d.lines * k }
    }
}

/// How many notches an event stands for.
fn count(d: AxisDelta, continuous: bool) -> f64 {
    if d.notches != 0.0 {
        d.notches
    } else if continuous {
        d.points / STEP_POINTS
    } else if d.lines != 0.0 {
        // macOS has already accelerated this number, so only its direction is useful.
        d.lines.signum()
    } else {
        0.0
    }
}

fn modified(layer: &crate::config::ModifierLayer, mods: Mods) -> Modified {
    let mut out = Modified { mods, speed: 1.0, switch: false, zoom: 0.0, touch: None };
    for (key, _) in Mods::ALL {
        if !mods.has(key) {
            continue;
        }
        match layer.get(key) {
            None | Some(ModifierAction::Default) => continue,
            Some(ModifierAction::Ignore) => {}
            Some(ModifierAction::SwitchAxis) => out.switch = !out.switch,
            Some(ModifierAction::Speed(x)) => out.speed *= x,
            Some(ModifierAction::Zoom) => out.zoom = 1.0,
            Some(ModifierAction::ZoomReversed) => out.zoom = -1.0,
            Some(ModifierAction::Pinch) => out.touch = Some((Touch::Pinch, 1.0)),
            Some(ModifierAction::PinchReversed) => out.touch = Some((Touch::Pinch, -1.0)),
            Some(ModifierAction::Rotate) => out.touch = Some((Touch::Rotate, 1.0)),
            Some(ModifierAction::RotateReversed) => out.touch = Some((Touch::Rotate, -1.0)),
        }
        // The key did its job here, so the app must not react to it as well.
        out.mods = out.mods.without(key);
    }
    out
}
