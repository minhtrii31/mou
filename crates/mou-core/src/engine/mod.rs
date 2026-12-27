//! Decides what happens to every mouse event.
//!
//! The engine gets events with a time and answers each with a [`Verdict`] about the event itself plus a
//! list of [`Effect`]s to carry out before it. It never blocks and never fails: when it has no opinion,
//! the event passes unchanged.

mod buttons;
mod held;
mod scroll;
mod trace;

pub use trace::Trace;

use crate::action::{Action, Command, Distance, Touch};
use crate::config::{Config, MoveScroll};
use crate::keys::Combo;
use crate::resolve::{Context, Resolved, resolve};
use crate::types::{Button, DeviceId, DeviceInfo, DeviceKind, Dir, MS, Mods, Ns, Point};
use crate::wheel::WheelKind;
use buttons::{Again, Auto, Candidate, Press};
use held::{DockDrag, DragLock, Switcher};
use scroll::WheelState;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub t: Ns,
    pub device: Option<DeviceId>,
    pub mods: Mods,
    pub pos: Point,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// `clicks` is 2 for the second press of a double click, and so on.
    Down {
        button: Button,
        clicks: u8,
    },
    Up {
        button: Button,
    },
    /// `drag` is the button macOS thinks is being dragged.
    Move {
        dx: f64,
        dy: f64,
        drag: Option<Button>,
    },
    Wheel(WheelInput),
    /// The modifier keys changed.
    Mods,
}

/// One axis of a wheel event. Up and left are positive.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AxisDelta {
    /// What the wheel itself reported, before macOS changed it. 0 if unknown.
    pub notches: f64,
    pub lines: f64,
    /// `lines` as most apps read them: at least one for every event.
    pub whole: f64,
    pub points: f64,
}

impl AxisDelta {
    /// Whole lines, or the best guess if an event does not have any.
    pub(crate) fn whole_lines(&self) -> f64 {
        [self.whole, self.notches, self.lines, self.points / scroll::POINTS_PER_LINE]
            .into_iter()
            .find(|v| *v != 0.0)
            .unwrap_or_default()
    }

    /// The same for a wheel that sends `m` small steps for a notch, which macOS takes for whole ones.
    #[must_use]
    pub fn in_steps(&self, m: f64) -> Self {
        // macOS sees many events in a short time and accelerates each of them. A single step does not say how
        // fast the wheel turns, but several in one event do.
        let steps = self.notches.abs();
        let whole = if steps == 0.0 {
            self.whole
        } else {
            let faster = (self.whole.abs() - steps).max(0.0) * (1.0 - 1.0 / steps).max(0.0);
            (steps + faster).copysign(self.notches)
        };
        Self { notches: self.notches / m, lines: self.lines / m, whole: whole / m, points: self.points / m }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WheelInput {
    pub vertical: AxisDelta,
    pub horizontal: AxisDelta,
    /// In pixels rather than lines.
    pub continuous: bool,
    /// Has phases, as from a trackpad or Magic Mouse.
    pub gesture: bool,
    /// A gesture whose fingers are still there, not the momentum after them.
    pub fingers: bool,
    /// macOS "natural scrolling" has flipped the signs.
    pub flipped: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AxisOut {
    pub lines: i64,
    pub points: i64,
    /// In lines, with fractions.
    pub exact: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Began,
    Changed,
    Ended,
    /// Ended without a result.
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollOut {
    pub vertical: AxisOut,
    pub horizontal: AxisOut,
    pub continuous: bool,
    pub phase: Option<Phase>,
    /// The page moves by itself, as after fingers have left the trackpad.
    pub momentum: bool,
    pub mods: Mods,
}

/// What to do with the event itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    Pass,
    Drop,
    /// The same press or release, for another button.
    Button(Button),
    Scroll(ScrollOut),
    /// Pointer movement without a button.
    Move,
    /// Dragging with another button.
    Drag(Button),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyState {
    Down,
    Repeat,
    Up,
}

/// Something to do in addition to the event, before it.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Button {
        button: Button,
        down: bool,
        pos: Point,
        clicks: u8,
        mods: Mods,
    },
    Scroll(ScrollOut),
    Keys {
        combo: Combo,
        state: KeyState,
    },
    /// For the action thread.
    Run(Action),
    /// The swipe that goes back or forward in Apple's apps.
    Navigate {
        forward: bool,
    },
    /// A pinch, or a rotation in degrees.
    Touch {
        kind: Touch,
        phase: Phase,
        amount: f64,
    },
    /// The swipe with three fingers that moves between spaces.
    Dock(DockSwipe),
    /// Steps through the app switcher, which stays open until [`Apps::Done`].
    Apps(Apps),
    /// Slows the pointer of a device, or lets it go again.
    SlowPointer {
        device: Option<DeviceId>,
        on: bool,
    },
    /// Put the pointer back.
    Warp(Point),
    /// Show the auto scroll mark, or hide it.
    AutoScrollMark(Option<Point>),
    /// Ask whether there is something clickable here; answer with [`Engine::pressable`].
    AskPressable {
        id: u32,
        pos: Point,
    },
    WheelDetected {
        device: DeviceId,
        kind: WheelKind,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Apps {
    Next,
    Previous,
    Done,
}

/// One moment of a swipe with three fingers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockSwipe {
    pub phase: Phase,
    /// How far the hand has moved since the start; 1 is a whole screen. Right is positive.
    pub progress: f64,
    /// The same per second.
    pub speed: f64,
}

/// Why everything has to be let go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Release {
    /// The device is gone, so no release will ever come from it.
    Gone(DeviceId),
    /// mou stops handling events; real releases will reach the apps by themselves.
    Stop,
}

/// Key repeat as set in System Settings.
#[derive(Clone, Copy, Debug)]
pub struct RepeatTiming {
    pub delay: Ns,
    pub interval: Ns,
}

pub struct Engine {
    config: Arc<Config>,
    context: Context,
    devices: HashMap<DeviceId, DeviceInfo>,
    last_mouse: Option<DeviceId>,
    watch_mouse: bool,
    needed: bool,
    cache: HashMap<Option<DeviceId>, Arc<Resolved>>,
    repeat: RepeatTiming,
    any_always_move_scroll: bool,

    presses: Vec<Press>,
    candidates: Vec<Candidate>,
    last_up: HashMap<(Option<DeviceId>, Button), Ns>,
    /// Waits for the second press of a double press.
    again: Option<Again>,
    lock: Option<DragLock>,
    dock: Option<DockDrag>,
    switcher: Option<Switcher>,
    /// The device whose pointer is slow now.
    slow: Option<Option<DeviceId>>,
    /// Time of the event or timer that is being handled.
    now: Ns,
    /// The device whose mapping is being carried out.
    acting: Option<DeviceId>,
    auto: Option<Auto>,
    question: Option<(u32, Press)>,
    next_question: u32,
    move_scroll: scroll::PixelOut,
    move_anchor: Option<(Ns, Point)>,

    wheels: HashMap<Option<DeviceId>, WheelState>,

    effects: Vec<Effect>,
    tracing: bool,
    traces: Vec<Trace>,
}

impl Engine {
    /// The user has changed the key repeat in System Settings.
    pub fn set_repeat(&mut self, repeat: RepeatTiming) {
        self.repeat = repeat;
    }

    pub fn new(config: Arc<Config>, repeat: RepeatTiming) -> Self {
        let mut e = Self {
            config: Arc::default(),
            context: Context::default(),
            devices: HashMap::new(),
            last_mouse: None,
            watch_mouse: false,
            needed: false,
            cache: HashMap::new(),
            repeat,
            any_always_move_scroll: false,
            presses: Vec::with_capacity(16),
            candidates: Vec::with_capacity(4),
            last_up: HashMap::new(),
            again: None,
            lock: None,
            dock: None,
            switcher: None,
            slow: None,
            now: 0,
            acting: None,
            auto: None,
            question: None,
            next_question: 0,
            move_scroll: scroll::PixelOut::default(),
            move_anchor: None,
            wheels: HashMap::new(),
            effects: Vec::with_capacity(16),
            tracing: false,
            traces: Vec::new(),
        };
        e.set_config(config);
        e
    }

    /// Takes a new configuration. Buttons that are down keep the behavior they started with.
    pub fn set_config(&mut self, config: Arc<Config>) {
        self.any_always_move_scroll =
            config.rules.iter().any(|r| r.enabled && r.pointer.move_to_scroll == Some(MoveScroll::Always));
        self.config = config;
        self.devices_or_rules_changed();
        self.cache.clear();
    }

    pub fn set_context(&mut self, context: Context) {
        if self.context.app != context.app {
            // The rest of a glide belongs to the window it started in.
            self.stop_flows(None);
        }
        if self.context != context {
            self.context = context;
            self.cache.clear();
        }
    }

    pub fn context(&self) -> &Context {
        &self.context
    }

    pub fn device_added(&mut self, id: DeviceId, info: DeviceInfo) {
        self.devices.insert(id, info);
        self.devices_or_rules_changed();
        self.cache.clear();
    }

    pub fn device_removed(&mut self, t: Ns, id: DeviceId) {
        self.release_all(t, Release::Gone(id));
        self.devices.remove(&id);
        self.devices_or_rules_changed();
        if self.last_mouse == Some(id) {
            self.last_mouse = None;
        }
        self.wheels.remove(&Some(id));
        self.last_up.retain(|(d, _), _| *d != Some(id));
        self.cache.clear();
    }

    pub fn devices(&self) -> &HashMap<DeviceId, DeviceInfo> {
        &self.devices
    }

    pub fn wheel_state(&self, id: DeviceId) -> (Option<WheelKind>, f64) {
        self.wheels.get(&Some(id)).map_or((None, 0.0), |w| (w.observer.kind(), w.observer.progress()))
    }

    /// Settings for a device in the current context.
    pub fn settings(&mut self, device: Option<DeviceId>) -> Arc<Resolved> {
        if let Some(r) = self.cache.get(&device) {
            return r.clone();
        }
        let info = device.and_then(|d| self.devices.get(&d));
        let r = Arc::new(resolve(&self.config, info, &self.context));
        self.cache.insert(device, r.clone());
        r
    }

    /// Moves the effects collected so far into `out`.
    pub fn take_effects(&mut self, out: &mut Vec<Effect>) {
        out.append(&mut self.effects);
    }

    pub fn set_tracing(&mut self, on: bool) {
        self.tracing = on;
        self.traces.clear();
    }

    pub fn take_traces(&mut self) -> Vec<Trace> {
        std::mem::take(&mut self.traces)
    }

    fn devices_or_rules_changed(&mut self) {
        // With several mice, even a plain movement can disambiguate the next button.
        self.watch_mouse = self.devices.values().filter(|d| d.kind == DeviceKind::Mouse).nth(1).is_some()
            && self.config.rules.iter().any(|r| {
                r.enabled
                    && !r.when.device.is_empty()
                    && (r.buttons != Default::default() || r.pointer.move_to_scroll.is_some())
            });
        self.needed = self.devices.values().any(|d| d.kind == DeviceKind::Mouse)
            || self.config.rules.iter().any(|r| {
                let of = &r.when.device;
                r.enabled && (of.is_empty() || self.devices.values().any(|d| of.matches(d)))
            });
    }

    /// Activity from a known sender. A guess must never become evidence for the next guess.
    pub fn mouse_activity(&mut self, id: DeviceId) {
        if self.devices.get(&id).is_some_and(|i| i.kind == DeviceKind::Mouse) {
            self.last_mouse = Some(id);
        }
    }

    pub fn handle(&mut self, mut ev: Event) -> Verdict {
        if let Some(id) = ev.device
            && !matches!(ev.kind, Kind::Mods)
        {
            self.mouse_activity(id);
        }
        let sender = ev.device;
        ev.device = self.identify(&ev);
        self.now = ev.t;
        self.hide_switcher_key(&mut ev);
        // Deadlines that passed before this event come first, even if the timer has not fired yet.
        self.on_timer(ev.t);
        let effects = self.effects.len();
        let verdict = match ev.kind {
            Kind::Down { button, clicks } => {
                let inferred = ev.device.is_some() && ev.device != sender;
                self.down(&ev, button, clicks, inferred)
            }
            Kind::Up { button } => self.up(&ev, button),
            Kind::Move { dx, dy, drag } => self.moved(&ev, dx, dy, drag),
            Kind::Wheel(w) => self.wheel(&ev, w),
            Kind::Mods => {
                self.end_touches(ev.t, true);
                self.switcher_mods(ev.mods);
                Verdict::Pass
            }
        };
        if self.tracing {
            self.trace(&ev, verdict, effects);
        }
        verdict
    }

    /// Keep a drag or release with its press. Resolve new presses independently.
    fn identify(&self, ev: &Event) -> Option<DeviceId> {
        let known = ev.device.filter(|d| self.devices.contains_key(d));
        if let Kind::Up { button } | Kind::Move { drag: Some(button), .. } = ev.kind {
            return self.press_device(button, known);
        }
        if known.is_some() {
            return known;
        }
        let button = match ev.kind {
            Kind::Down { button, .. } if button >= Button::MIDDLE && button.is_standard() => Some(button),
            Kind::Wheel(w) if !w.gesture && !w.continuous => None,
            // Primary clicks and continuous scrolling could be from a trackpad.
            _ => return None,
        };
        // A receiver that declares three buttons cannot identify a fourth button. An
        // absent count proves nothing. This also works before the first move or scroll.
        let eligible = |d: &DeviceInfo| {
            d.kind == DeviceKind::Mouse && button.is_none_or(|b| d.buttons.is_none_or(|n| n == 0 || n > b.0))
        };
        let mut mice = self.devices.iter().filter(|(_, d)| eligible(d));
        let (&first, _) = mice.next()?;
        if mice.next().is_none() {
            return Some(first);
        }
        self.last_mouse.filter(|id| self.devices.get(id).is_some_and(eligible))
    }

    /// When [`Engine::on_timer`] has to run next.
    pub fn next_deadline(&self) -> Option<Ns> {
        let held = [self.again_deadline(), self.switcher_deadline()].into_iter().flatten();
        self.button_deadline().into_iter().chain(self.touch_deadline()).chain(held).min()
    }

    pub fn on_timer(&mut self, t: Ns) {
        self.now = t;
        self.again_timer(t);
        self.button_timer(t);
        self.end_touches(t, false);
        self.switcher_timer(t);
    }

    /// Whether display frames are needed now.
    pub fn needs_frames(&self) -> bool {
        self.auto.as_ref().is_some_and(Auto::is_running) || self.wheels.values().any(WheelState::is_moving)
    }

    /// A restart must wait for every press, including actions that outlast their physical button.
    pub fn buttons_idle(&self) -> bool {
        self.presses.is_empty()
            && self.lock.is_none()
            && self.dock.is_none()
            && self.switcher.is_none()
            && self.again.is_none()
            && self.question.is_none()
            && self.auto.is_none()
    }

    /// Whether any event can concern mou at all. Without a mouse and without a rule for what is connected,
    /// every event would pass unchanged, so there is no reason to look at it.
    pub fn is_needed(&self) -> bool {
        self.needed
    }

    /// Whether pointer movement events are needed now.
    pub fn needs_motion(&self) -> bool {
        self.watch_mouse
            || self.any_always_move_scroll
            || self.auto.is_some()
            || self.lock.is_some()
            || !self.candidates.is_empty()
            || self.presses.iter().any(Press::affects_motion)
    }

    /// Whether the app under the pointer matters for something else than rules.
    pub fn needs_app(&self) -> bool {
        self.config.rules.iter().any(|r| {
            let swipes = r.buttons.back_forward.is_some_and(|b| b != crate::config::BackForward::Off);
            let goes = |a: &Action| matches!(a, Action::Command(Command::GoBack | Command::GoForward));
            r.enabled && (swipes || r.buttons.map.iter().flat_map(|m| &m.0).any(|m| m.actions().any(goes)))
        })
    }

    /// Lets go of everything mou holds down.
    pub fn release_all(&mut self, t: Ns, why: Release) {
        self.release_buttons(t, why);
        match why {
            Release::Gone(d) => self.stop_flows(Some(d)),
            Release::Stop => {
                self.last_mouse = None;
                self.stop_flows(None);
            }
        }
        self.end_touches(t, true);
    }

    /// Does an action that has no duration.
    fn perform(&mut self, action: &Action, pos: Point, clicks: u8) {
        match action {
            Action::Default | Action::Nothing => {}
            Action::Keys(k) => self.tap_keys(k.clone()),
            Action::Command(Command::GoBack) => self.go(false, pos),
            Action::Command(Command::GoForward) => self.go(true, pos),
            Action::Command(Command::NextApp) => {
                self.effects.extend([Effect::Apps(Apps::Next), Effect::Apps(Apps::Done)]);
            }
            Action::Command(Command::PreviousApp) => {
                self.effects.extend([Effect::Apps(Apps::Previous), Effect::Apps(Apps::Done)]);
            }
            Action::Command(Command::DragLock) => self.start_drag_lock(pos),
            Action::Command(Command::SlowPointer) => {
                let device = self.acting;
                self.slow_pointer(device, self.slow.is_none());
            }
            Action::Button(b) => self.click(*b, pos, clicks, Mods::NONE),
            Action::DoubleClick => {
                self.click(Button::LEFT, pos, 1, Mods::NONE);
                self.click(Button::LEFT, pos, 2, Mods::NONE);
            }
            Action::Scroll(dir, distance) => {
                let sign = if matches!(dir, Dir::Up | Dir::Left) { 1.0 } else { -1.0 };
                let (amount, continuous) = match distance {
                    Distance::System => (3.0, false),
                    Distance::Lines(n) => (*n, false),
                    Distance::Pixels(n) => (*n, true),
                };
                let lines = if continuous { amount / 10.0 } else { amount } * sign;
                let points = if continuous { amount } else { amount * 10.0 } * sign;
                let a = AxisOut { lines: lines.round() as i64, points: points.round() as i64, exact: lines };
                let vertical = matches!(dir, Dir::Up | Dir::Down);
                self.effects.push(Effect::Scroll(ScrollOut {
                    vertical: if vertical { a } else { AxisOut::default() },
                    horizontal: if vertical { AxisOut::default() } else { a },
                    continuous,
                    phase: None,
                    momentum: false,
                    mods: Mods::NONE,
                }));
            }
            Action::Command(c) if c.touch().is_some() => {
                let Some((kind, sign)) = c.touch() else { return };
                self.touch(self.acting, kind, sign * 3.0);
            }
            Action::Command(c) if c.keys().is_some() => {
                self.tap_keys(c.keys().unwrap_or_default().parse().expect("a test checks these keys"));
            }
            Action::Command(_) | Action::Run(_) | Action::Open(_) | Action::Profile(_) => {
                self.effects.push(Effect::Run(action.clone()));
            }
        }
    }

    fn tap_keys(&mut self, combo: Combo) {
        self.effects.push(Effect::Keys { combo: combo.clone(), state: KeyState::Down });
        self.effects.push(Effect::Keys { combo, state: KeyState::Up });
    }

    fn click(&mut self, button: Button, pos: Point, clicks: u8, mods: Mods) {
        if button.is_standard() {
            self.effects.push(Effect::Button { button, down: true, pos, clicks, mods });
            self.effects.push(Effect::Button { button, down: false, pos, clicks, mods });
        }
    }
}

/// What one notch adds to a gesture: a factor, or degrees.
const fn touch_step(kind: Touch) -> f64 {
    match kind {
        Touch::Pinch => 0.06,
        Touch::Rotate => 4.0,
    }
}

/// Bundle IDs of apps that ignore the back and forward buttons but understand the swipe.
const SWIPE_APPS: [&str; 6] = [
    "com.apple.*",
    "org.mozilla.firefox*",
    "org.mozilla.nightly",
    "com.operasoftware.*",
    "com.binarynights.ForkLift*",
    "org.mozilla.thunderbird",
];

/// Buttons of a chord must go down within this time.
pub const CHORD_WINDOW: Ns = 80 * MS;

#[cfg(test)]
mod tests;
