//! The event thread: taps, engine, and display frames. Nothing here may wait: no files, no locks shared
//! with slow code, no questions to other processes.

use super::actions::{self, Request};
use super::capture::Capture;
use super::hover;
use super::latency::{Latency, Summary};
use super::mouse::Inputs;
use super::{News, Tell};
use mou_core::config::Config;
use mou_core::curve::Carry;
use mou_core::engine::{
    AxisDelta, AxisOut, Effect, Engine, Event, KeyState, Kind, Release, RepeatTiming, ScrollOut, Trace,
    Verdict, WheelInput,
};
use mou_core::keys::Combo;
use mou_core::resolve::Context;
use mou_core::types::{AppInfo, Button, DeviceId, DeviceInfo, MS, Mods, Ns, Point, SEC};
use mou_sys::display::{Display, FrameLink, LinkSeed};
use mou_sys::event::RawEvent;
use mou_sys::keymap::KeyMap;
use mou_sys::post::{self, Poster};
use mou_sys::runloop::{self, Source, Timer, Waker};
use mou_sys::tap::{Tap, TapKind};
use mou_sys::{guard, permission, time};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

pub enum Message {
    Config(Arc<Config>),
    Profile(Option<Arc<str>>),
    /// The app under the pointer.
    App(Option<Arc<AppInfo>>),
    Displays(Vec<Display>, Vec<(u32, LinkSeed)>),
    Added(DeviceId, DeviceInfo),
    Inputs(Inputs),
    Removed(DeviceId),
    /// Start or stop changing events.
    Active(bool),
    /// Whether macOS flips the scroll direction.
    Natural(bool),
    /// Another window may be under the pointer although the pointer has not moved.
    Look,
    /// How fast macOS repeats a key: the delay before the first repetition, and the time between two.
    Repeat(Ns, Ns),
    Keys(KeyMap),
    Pressable(u32, bool),
    /// A special button that only the driver sees.
    Control(DeviceId, u16, bool),
    /// Steps per notch of a wheel in high-resolution mode.
    Multiplier(DeviceId, f64),
    Trace(bool),
    Capture(bool),
    /// Treat events of `mou_sys::rehearse` as if they came from these devices.
    Rehearse([DeviceId; 2]),
    /// Let go of everything, for example before sleep.
    ReleaseAll,
    Latency(Sender<Summary>),
    /// The same as news, for whoever must not wait.
    TellLatency,
    ButtonsIdle(Sender<bool>),
    /// Ends the thread. The answer comes when everything is released.
    Stop(Sender<()>),
}

/// Sends messages to the event thread.
#[derive(Clone)]
pub struct Events {
    queue: Sender<Message>,
    waker: Waker,
}

impl Events {
    pub fn send(&self, m: Message) {
        if self.queue.send(m).is_ok() {
            self.waker.wake();
        }
    }

    /// Stops the thread and waits until all buttons and keys are released.
    pub fn stop(&self) {
        let (tx, rx) = channel();
        self.send(Message::Stop(tx));
        let _ = rx.recv_timeout(std::time::Duration::from_secs(2));
    }

    /// Waits for the answer, so this is only for checks.
    pub fn latency(&self) -> Option<Summary> {
        let (tx, rx) = channel();
        self.send(Message::Latency(tx));
        rx.recv_timeout(std::time::Duration::from_millis(200)).ok()
    }

    /// Ask only when an update is ready. If the event thread is busy, try again later.
    pub fn can_restart(&self) -> bool {
        let (tx, rx) = channel();
        self.send(Message::ButtonsIdle(tx));
        matches!(rx.recv_timeout(std::time::Duration::from_millis(10)), Ok(true)) && post::buttons_idle()
    }
}

pub fn start(
    config: Arc<Config>,
    repeat: (Ns, Ns),
    tell: Tell,
    actions: Sender<Request>,
    hover: Sender<hover::Message>,
) -> Events {
    let (ready_tx, ready_rx) = channel();
    std::thread::Builder::new()
        .name("mou.events".into())
        .spawn(move || {
            time::make_thread_interactive();
            let (tx, rx) = channel();
            let repeat = RepeatTiming { delay: repeat.0, interval: repeat.1 };
            let inner = Worker::new(config, repeat, tell, actions, hover);
            let source = {
                let w = inner.clone();
                Source::new(move || receive(&w, &rx))
            };
            let _ = ready_tx.send(Events { queue: tx, waker: source.waker() });
            runloop::run();
        })
        .expect("the event thread can start");
    ready_rx.recv().expect("the event thread is running")
}

struct Taps {
    buttons: Tap,
    motion: Tap,
    keys: Tap,
}

struct Timers {
    /// Long presses, key repeat, and similar.
    deadline: Timer,
    /// Replaces the display link if that is silent.
    frame: Timer,
    /// Looks after the taps.
    health: Timer,
    /// The pointer has moved since the last look.
    hover: Timer,
    /// Asks where the pointer is while the tap for movement rests.
    follow: Timer,
    /// Windows have had time to open or close.
    opened: Timer,
    traces: Timer,
}

struct Worker {
    me: Weak<RefCell<Worker>>,
    engine: Engine,
    inputs: Inputs,
    last_sender: u64,
    poster: Poster,
    tell: Tell,
    actions: Sender<Request>,
    hold: Arc<actions::Hold>,
    hover: Sender<hover::Message>,
    active: bool,
    taps: Option<Taps>,
    timers: Option<Timers>,
    natural: bool,
    displays: Vec<Display>,
    links: Vec<(u32, FrameLink)>,
    /// Index of the display with the pointer.
    display: Option<usize>,
    last_frame: Ns,
    /// Modifier keys that a mapped button holds.
    held: Vec<Combo>,
    effects: Vec<Effect>,
    multipliers: HashMap<DeviceId, (f64, [Carry; 2])>,
    synthetic: bool,
    rehearsal: Option<[DeviceId; 2]>,
    uses: Uses,
    last_look: Ns,
    /// The timer for the next look is set.
    look_is_due: bool,
    /// Where the pointer was at the last look.
    looked: Point,
    follow: Follow,
    /// The device that moved the pointer last.
    moved_by: Option<DeviceId>,
    pointer: Point,
    capture: Option<Capture>,
    traces: Vec<Trace>,
    tracing: bool,
    latency: Latency,
}

/// Which parts of the context the current config needs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Uses {
    app: bool,
    display: bool,
    focus: bool,
}

/// How mou notices that another app is under the pointer. Every event that passes through a tap costs time, so the
/// tap only reports that a movement begins. After that, asking now and then is enough.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Follow {
    /// The tap waits for a movement.
    #[default]
    Waiting,
    /// A movement has begun, and the tap is about to go off.
    Begun,
    /// The tap is off. The pointer was somewhere else at this time.
    Asking(Ns),
}

type Shared = Rc<RefCell<Worker>>;

const HEALTH_INTERVAL: Ns = 5 * SEC;
/// The window under the pointer is looked up at most this often.
const LOOK_INTERVAL: Ns = 30 * MS;
/// If the tap went off while it holds an event, the next one would overtake it. This is the gap between two.
const HAND_BACK: Ns = 2 * MS;
const FOLLOW_INTERVAL: Ns = 50 * MS;
/// After this time in one place, the movement is over.
const REST: Ns = 300 * MS;
const FALLBACK_FRAME: Ns = 8 * MS;
const LINK_SILENCE: Ns = 50 * MS;
const MAX_PANICS: u32 = 3;

fn receive(w: &Shared, rx: &Receiver<Message>) {
    // One borrow per message, so that a failure in one does not lose the others.
    while let Ok(m) = rx.try_recv() {
        guard::guard((), || w.borrow_mut().message(m));
    }
}

impl Worker {
    fn new(
        config: Arc<Config>,
        repeat: RepeatTiming,
        tell: Tell,
        actions: Sender<Request>,
        hover: Sender<hover::Message>,
    ) -> Shared {
        let w = Rc::new_cyclic(|me| {
            RefCell::new(Self {
                me: me.clone(),
                engine: Engine::new(config.clone(), repeat),
                inputs: Inputs::default(),
                last_sender: 0,
                poster: Poster::new(),

                tell,
                actions,
                hold: Arc::default(),
                hover,
                active: false,
                taps: None,
                timers: None,
                natural: true,
                displays: vec![],
                links: vec![],
                display: None,
                last_frame: 0,
                held: vec![],
                effects: Vec::with_capacity(32),
                multipliers: HashMap::new(),
                synthetic: false,
                rehearsal: None,
                uses: Uses::default(),
                last_look: 0,
                look_is_due: false,
                looked: Point::default(),
                follow: Follow::default(),
                moved_by: None,
                pointer: Point::default(),
                capture: None,
                traces: vec![],
                tracing: false,
                latency: Latency::default(),
            })
        });
        let timer = |f: fn(&mut Self)| {
            let me = Rc::downgrade(&w);
            Timer::new(move || {
                if let Some(w) = me.upgrade() {
                    f(&mut w.borrow_mut());
                }
            })
        };
        w.borrow_mut().timers = Some(Timers {
            deadline: timer(Self::deadline),
            frame: timer(Self::fallback_frame),
            health: timer(Self::health).with_leeway(HEALTH_INTERVAL / 5),
            hover: timer(Self::look_after_moving),
            follow: timer(Self::follow),
            opened: timer(Self::look),
            traces: timer(Self::send_traces),
        });
        w.borrow_mut().configure(config);
        w
    }

    fn message(&mut self, m: Message) {
        let t = time::now();
        match m {
            Message::Config(c) => self.configure(c),
            Message::Profile(p) => {
                let cx = Context { profile: p, ..self.engine.context().clone() };
                self.engine.set_context(cx);
            }
            Message::App(a) => {
                let cx = Context { app: a, ..self.engine.context().clone() };
                self.engine.set_context(cx);
            }
            Message::Displays(list, seeds) => self.set_displays(list, seeds),
            Message::Added(id, info) => self.engine.device_added(id, info),
            Message::Removed(id) => {
                self.engine.device_removed(t, id);
                self.lose_captured_buttons();
                self.multipliers.remove(&id);
            }
            Message::Inputs(inputs) => self.inputs = inputs,
            Message::Active(on) => self.set_active(on),
            Message::Natural(n) => self.natural = n,
            Message::Look => self.look_soon(),
            Message::Keys(k) => self.poster.set_keymap(k),
            Message::Pressable(id, yes) => self.engine.pressable(id, yes),
            Message::Control(device, control, down) => self.control(t, device, control, down),
            Message::Multiplier(id, m) => {
                self.multipliers.remove(&id);
                if m > 1.0 {
                    self.multipliers.insert(id, (m, [Carry::default(), Carry::default()]));
                }
            }
            Message::Trace(on) => {
                self.tracing = on;
                self.engine.set_tracing(on);
                self.traces.clear();
            }
            Message::Capture(true) => self.capture = Some(Capture::default()),
            Message::Capture(false) => {
                if let Some(c) = &mut self.capture {
                    c.cancel();
                }
                self.capture.take_if(|c| c.is_over());
            }
            Message::Rehearse(ids) => self.rehearsal = Some(ids),
            Message::ReleaseAll => {
                self.engine.release_all(t, Release::Stop);
                self.lose_captured_buttons();
            }
            Message::Repeat(delay, interval) => {
                self.engine.set_repeat(RepeatTiming { delay, interval });
            }
            Message::ButtonsIdle(tx) => {
                let idle = self.capture.is_none() && self.held.is_empty() && self.engine.buttons_idle();
                let _ = tx.send(idle);
                return;
            }
            Message::Latency(tx) => {
                let _ = tx.send(self.latency_now());
            }
            Message::TellLatency => (self.tell)(News::Latency(self.latency_now())),
            Message::Stop(tx) => {
                self.set_active(false);
                let _ = tx.send(());
            }
        }
        self.finish();
    }

    fn latency_now(&self) -> Summary {
        let mut s = self.latency.summary();
        s.interruptions = self
            .taps
            .as_ref()
            .map_or(0, |t| t.buttons.interruptions() + t.motion.interruptions() + t.keys.interruptions());
        s
    }

    fn lose_captured_buttons(&mut self) {
        if let Some(c) = &mut self.capture {
            c.lose_buttons();
        }
        self.capture.take_if(|c| c.is_over());
    }

    fn configure(&mut self, c: Arc<Config>) {
        self.synthetic = c.general.change_synthetic_events;
        let knew_display = std::mem::replace(&mut self.uses.display, c.uses_displays());
        self.uses.focus = c.rules.iter().any(|r| r.enabled && r.pointer.focus_follows_pointer == Some(true));
        let by_app = c.uses_apps();
        self.engine.set_config(c);
        self.uses.app = by_app || self.engine.needs_app();
        if self.uses.display && !knew_display {
            // Nobody has followed the pointer from display to display before.
            if let Some(p) = post::pointer() {
                self.set_pointer(p);
            }
            (self.tell)(News::Display(self.engine.context().display.clone()));
        }
        self.look();
    }

    fn set_displays(&mut self, list: Vec<Display>, seeds: Vec<(u32, LinkSeed)>) {
        self.links = seeds
            .into_iter()
            .map(|(id, seed)| {
                let me = self.me.clone();
                let link = FrameLink::start(seed, move |t| {
                    if let Some(w) = me.upgrade()
                        && let Ok(mut w) = w.try_borrow_mut()
                    {
                        w.frame(t);
                    }
                });
                (id, link)
            })
            .collect();
        self.displays = list;
        self.display = None;
        if let Some(p) = post::pointer() {
            self.set_pointer(p);
        }
    }

    fn set_active(&mut self, on: bool) {
        if on == (self.active && self.taps.is_some()) {
            return;
        }
        self.active = on;
        if !on {
            self.stop_following();
            self.engine.release_all(time::now(), Release::Stop);
            self.capture = None;
            self.finish();
            self.taps = None;
            if let Some(t) = &self.timers {
                t.health.set(None);
            }
            return;
        }
        let tap = |kind| {
            let me = self.me.clone();
            Tap::new(kind, move |e| me.upgrade().is_none_or(|w| event(&w, e)))
        };
        let taps = (tap(TapKind::Buttons), tap(TapKind::Motion), tap(TapKind::Keys));
        let (Some(buttons), Some(motion), Some(keys)) = taps else {
            self.active = false;
            return (self.tell)(News::NoTaps);
        };
        // `finish` switches them on as far as they are needed.
        self.taps = Some(Taps { buttons, motion, keys });
        self.schedule_health();
    }

    // ---- events ----

    /// Returns whether the event may pass.
    fn event(&mut self, e: &RawEvent<'_>) -> bool {
        let start = time::now();
        let pass = self.decide(e, start);
        self.finish();
        self.latency.add(time::now() - start);
        pass
    }

    fn decide(&mut self, e: &RawEvent<'_>, t: Ns) -> bool {
        if e.is_ours() {
            return true;
        }
        let motion = e.is_motion();
        let engine_needs_it = !motion || self.engine.needs_motion();
        let hardware = engine_needs_it || (motion && self.uses.focus);
        let rehearsed = self.rehearsal.and_then(|ids| Some(ids[e.rehearsed()?]));
        let (device, raw) = match rehearsed {
            Some(d) => (Some(d), [0.0; 2]),
            None if hardware => e.hardware(),
            None => (None, [0.0; 2]),
        };
        let Some(mut kind) = e.decode(raw, self.natural) else {
            // A key, while a mapped button holds a modifier.
            e.add_mods(self.held_mods());
            return true;
        };
        let synthetic = e.is_synthetic();
        if synthetic && rehearsed.is_none() {
            let wanted = self.synthetic && matches!(kind, Kind::Wheel(_));
            if !wanted {
                return true;
            }
        }
        self.set_pointer(e.position());
        if motion {
            self.pointer_moved(t, device);
            if matches!(kind, Kind::Move { drag: None, .. }) {
                self.begin_following();
            }
        } else if self.uses.app && self.follow != Follow::Waiting && self.pointer != self.looked {
            self.look_at_pointer(t);
        }
        let mods = e.mods().with(self.held_mods());
        if let Some(c) = &mut self.capture {
            let a = c.handle(&kind, mods);
            if let Some(t) = a.trigger {
                (self.tell)(News::Captured(t));
            }
            self.capture.take_if(|c| c.is_over());
            if !a.pass {
                return false;
            }
        }
        if !engine_needs_it {
            return true;
        }
        let mut device = device;
        if rehearsed.is_none() && !synthetic {
            let at = e.timestamp();
            if device.is_none()
                && let Kind::Down { button, .. } | Kind::Up { button } = kind
            {
                let down = matches!(kind, Kind::Down { .. });
                device = self.inputs.sender(button, down, at);
                if device.is_none()
                    && down
                    && button >= Button::MIDDLE
                    && let Some(id) = self.inputs.recent(self.last_sender, at)
                {
                    self.engine.mouse_activity(id);
                }
            }
            if device.is_some_and(|id| {
                self.engine.devices().get(&id).is_some_and(|d| d.kind == mou_core::types::DeviceKind::Mouse)
            }) {
                self.last_sender = at;
            }
        }
        let multiplier = match (&mut kind, device) {
            (Kind::Wheel(w), Some(d)) => self.scale(w, d),
            _ => false,
        };
        let verdict = self.engine.handle(Event { t, device, mods, pos: self.pointer, kind });
        if self.uses.app && matches!(kind, Kind::Up { .. }) {
            // A click often opens or closes a window.
            self.look_soon();
        }
        // Everything the engine wants to happen comes before the event itself.
        self.run_effects();
        e.add_mods(self.held_mods());
        match verdict {
            Verdict::Pass => {
                if multiplier && let (Kind::Wheel(w), Some(d)) = (kind, device) {
                    let s = self.whole_steps(&w, d, mods);
                    e.set_scroll(&s);
                    return s.vertical.points != 0 || s.horizontal.points != 0;
                }
            }
            Verdict::Drop => return false,
            Verdict::Button(b) | Verdict::Drag(b) => e.set_button(b),
            Verdict::Scroll(s) => e.set_scroll(&s),
            Verdict::Move => e.set_plain_move(),
        }
        true
    }

    /// A wheel in high-resolution mode sends many small steps, which macOS takes for whole ones.
    fn scale(&self, w: &mut WheelInput, d: DeviceId) -> bool {
        let Some((m, _)) = self.multipliers.get(&d) else { return false };
        for a in [&mut w.vertical, &mut w.horizontal] {
            *a = a.in_steps(*m);
        }
        true
    }

    fn whole_steps(&mut self, w: &WheelInput, d: DeviceId, mods: Mods) -> ScrollOut {
        let Some((_, carry)) = self.multipliers.get_mut(&d) else { return no_scroll(mods) };
        let axis = |a: AxisDelta, c: &mut Carry| {
            // macOS moves ten pixels for a line.
            AxisOut { lines: a.lines.trunc() as i64, points: c.take(a.lines * 10.0), exact: a.lines }
        };
        let [cv, ch] = carry;
        let out = ScrollOut {
            vertical: axis(w.vertical, cv),
            horizontal: axis(w.horizontal, ch),
            continuous: true,
            ..no_scroll(mods)
        };
        // AppKit does not do it for pixels.
        let shift = mods.has(Mods::SHIFT) && w.vertical != AxisDelta::default();
        if shift { out.sideways() } else { out }
    }

    fn control(&mut self, t: Ns, device: DeviceId, control: u16, down: bool) {
        let button = Button::special(control);
        let kind = if down { Kind::Down { button, clicks: 1 } } else { Kind::Up { button } };
        let mods = post::current_mods().with(self.held_mods());
        if let Some(p) = post::pointer() {
            self.set_pointer(p);
        }
        if let Some(c) = &mut self.capture {
            let a = c.handle(&kind, mods);
            if let Some(t) = a.trigger {
                (self.tell)(News::Captured(t));
            }
            self.capture.take_if(|c| c.is_over());
            if !a.pass {
                return;
            }
        }
        // There is no event to pass on: without a mapping the control does nothing.
        self.engine.handle(Event { t, device: Some(device), mods, pos: self.pointer, kind });
    }

    fn held_mods(&self) -> Mods {
        self.held.iter().fold(Mods::NONE, |m, c| m.with(c.mods()))
    }

    // ---- what the engine wants ----

    fn run_effects(&mut self) {
        let mut effects = std::mem::take(&mut self.effects);
        self.engine.take_effects(&mut effects);
        for e in effects.drain(..) {
            self.run_effect(e);
        }
        self.effects = effects;
    }

    fn run_effect(&mut self, e: Effect) {
        match e {
            Effect::Button { button, down, pos, clicks, mods } => {
                self.poster.button(button, down, pos, clicks, mods.with(self.held_mods()));
            }
            Effect::Scroll(s) => self.poster.scroll(&s),
            Effect::Keys { combo, state } => {
                let only_modifiers = combo.0.iter().all(|k| k.modifier().is_some());
                match state {
                    KeyState::Down if only_modifiers => self.held.push(combo.clone()),
                    KeyState::Up if only_modifiers => {
                        if let Some(i) = self.held.iter().position(|c| *c == combo) {
                            self.held.remove(i);
                        }
                    }
                    _ => {}
                }
                self.poster.keys(&combo, state);
            }
            Effect::Run(a) => {
                let _ = self.actions.send(actions::Request::Run(a, self.pointer));
            }
            Effect::Navigate { forward } => self.poster.navigate(forward),
            Effect::Touch { kind, phase, amount } => self.poster.touch(kind, phase, amount),
            Effect::Dock(s) => {
                self.poster.dock(&s, self.natural);
            }
            Effect::Apps(a) => self.poster.apps(a),
            Effect::SlowPointer { device, on } => (self.tell)(News::SlowPointer(device, on)),
            Effect::Warp(p) => {
                if self.hold.ask(time::now()) {
                    let _ = self.actions.send(actions::Request::Warp(p, self.hold.clone()));
                }
            }
            Effect::AutoScrollMark(p) => (self.tell)(News::AutoScrollMark(p)),
            Effect::AskPressable { id, pos } => {
                let _ = self.actions.send(actions::Request::IsPressable(id, pos));
            }
            Effect::WheelDetected { device, kind } => (self.tell)(News::WheelDetected(device, kind)),
        }
    }

    /// Runs what is due and prepares what comes next. Ends every callback.
    fn finish(&mut self) {
        self.run_effects();
        if self.tracing {
            self.traces.extend(self.engine.take_traces());
        }
        let mut woke = false;
        let every = self.needs_every_movement();
        if (every || self.capture.is_some()) && self.follow != Follow::Waiting {
            self.stop_following();
        }
        if let Some(t) = &self.taps {
            // With only a trackpad and no rule for it, events do not even pass through mou.
            let needed = self.engine.is_needed()
                || self.capture.is_some()
                || self.tracing
                || self.rehearsal.is_some()
                || !self.held.is_empty()
                || !self.engine.buttons_idle();
            woke = needed && !t.buttons.is_enabled();
            t.buttons.enable(needed);
            let begins = self.uses.app && !matches!(self.follow, Follow::Asking(_));
            t.motion.enable(needed && (every || begins));
            t.keys.enable(!self.held.is_empty());
        }
        if woke {
            // Nobody has followed the pointer meanwhile.
            self.look();
        }
        let Some(timers) = &self.timers else { return };
        timers.deadline.set(self.engine.next_deadline());
        if !self.traces.is_empty() {
            timers.traces.set(Some(time::now() + 100 * MS));
        }
        let frames = self.engine.needs_frames();
        let now = self.display.and_then(|d| self.displays.get(d)).map(|d| d.id);
        for (id, link) in &self.links {
            link.set_running(frames && Some(*id) == now);
        }
        if !frames {
            self.last_frame = 0;
            timers.frame.set(None);
        } else if self.last_frame == 0 {
            // Starts the watch over the display link.
            self.last_frame = time::now();
            timers.frame.set(Some(self.last_frame + LINK_SILENCE));
        }
        if guard::panics() >= MAX_PANICS && self.active {
            self.set_active(false);
            (self.tell)(News::Broken);
        }
    }

    fn deadline(&mut self) {
        self.engine.on_timer(time::now());
        self.finish();
    }

    fn frame(&mut self, target: Ns) {
        self.last_frame = time::now();
        self.engine.on_frame(target);
        self.finish();
    }

    /// Runs only if a display link should have called and has not, for example on a display that sleeps.
    fn fallback_frame(&mut self) {
        let now = time::now();
        let mut next = self.last_frame + LINK_SILENCE;
        if now >= next {
            self.engine.on_frame(now);
            next = now + FALLBACK_FRAME;
            // The link stays "silent" until it really calls.
            self.last_frame = next.saturating_sub(LINK_SILENCE);
        }
        self.finish();
        if self.engine.needs_frames()
            && let Some(t) = &self.timers
        {
            t.frame.set(Some(next));
        }
    }

    // ---- context ----

    fn set_pointer(&mut self, p: Point) {
        self.pointer = p;
        if self.display.is_some_and(|d| self.displays[d].frame.contains(p)) {
            return;
        }
        self.display = self.displays.iter().position(|d| d.frame.contains(p));
        // The engine always knows the display, because a rule for it can be added at any time.
        let name = self.display.map(|d| self.displays[d].name.as_str());
        if name == self.engine.context().display.as_deref() {
            return;
        }
        let name = name.map(Arc::from);
        if self.uses.display {
            (self.tell)(News::Display(name.clone()));
        }
        let cx = Context { display: name, ..self.engine.context().clone() };
        self.engine.set_context(cx);
    }

    fn pointer_moved(&mut self, t: Ns, device: Option<DeviceId>) {
        if !self.uses.app && !self.uses.focus {
            return;
        }
        self.moved_by = device;
        if t >= self.last_look + LOOK_INTERVAL {
            self.look_at_pointer(t);
        } else if !self.look_is_due {
            // Also ask where the pointer comes to rest. One timer is enough for all movements until then.
            self.look_is_due = true;
            if let Some(timers) = &self.timers {
                timers.hover.set(Some(self.last_look + LOOK_INTERVAL));
            }
        }
    }

    /// Whether the start of a movement is not enough.
    fn needs_every_movement(&self) -> bool {
        let watch_display = self.uses.display && self.displays.len() > 1;
        self.engine.needs_motion() || self.uses.focus || watch_display
    }

    fn begin_following(&mut self) {
        let may = self.uses.app && self.capture.is_none() && !self.needs_every_movement();
        if may && self.follow == Follow::Waiting {
            self.follow = Follow::Begun;
            if let Some(timers) = &self.timers {
                timers.follow.set(Some(time::now() + HAND_BACK));
            }
        }
    }

    fn stop_following(&mut self) {
        self.follow = Follow::Waiting;
        if let Some(timers) = &self.timers {
            timers.follow.set(None);
        }
    }

    fn follow(&mut self) {
        let now = time::now();
        self.follow_to(now, post::pointer());
        self.finish();
        if self.follow == Follow::Waiting {
            // Whatever moved until the tap was on again.
            self.follow_to(now, post::pointer());
        } else if let Some(timers) = &self.timers {
            timers.follow.set(Some(now + FOLLOW_INTERVAL));
        }
    }

    fn follow_to(&mut self, t: Ns, p: Option<Point>) {
        let moved = p.filter(|p| *p != self.looked);
        if let Some(p) = moved {
            self.set_pointer(p);
            self.look_at_pointer(t);
        }
        self.follow = match self.follow {
            Follow::Begun => Follow::Asking(t),
            Follow::Asking(_) if moved.is_some() => Follow::Asking(t),
            Follow::Asking(since) if t < since + REST && self.uses.app => Follow::Asking(since),
            _ => Follow::Waiting,
        };
    }

    fn look_after_moving(&mut self) {
        // A movement may have been quicker than the timer.
        if std::mem::take(&mut self.look_is_due) {
            self.look_at_pointer(time::now());
        }
    }

    fn look_at_pointer(&mut self, t: Ns) {
        self.last_look = t;
        self.look_is_due = false;
        self.looked = self.pointer;
        let focus = self.uses.focus.then(|| self.engine.settings(self.moved_by)).and_then(|s| {
            let p = &s.pointer;
            p.focus_follows.then_some(hover::Focus { delay: p.focus_delay, raise: p.focus_raise })
        });
        let _ = self.hover.send(hover::Message::Pointer { at: self.pointer, focus });
    }

    fn look(&mut self) {
        if self.uses.app
            && let Some(at) = post::pointer()
        {
            let _ = self.hover.send(hover::Message::Pointer { at, focus: None });
        }
    }

    /// Looks at once, and again when windows have finished opening.
    fn look_soon(&mut self) {
        self.look();
        if self.uses.app
            && let Some(timers) = &self.timers
        {
            timers.opened.set(Some(time::now() + 400 * MS));
        }
    }

    // ---- care ----

    fn schedule_health(&self) {
        if let Some(t) = &self.timers {
            t.health.set(Some(time::now() + HEALTH_INTERVAL));
        }
    }

    fn health(&mut self) {
        let Some(t) = &self.taps else { return };
        if permission::may_have_taps() && t.buttons.check() && t.motion.check() && t.keys.check() {
            return self.schedule_health();
        }
        self.set_active(false);
        (self.tell)(News::NoTaps);
    }

    fn send_traces(&mut self) {
        if !self.traces.is_empty() {
            (self.tell)(News::Traces(std::mem::take(&mut self.traces)));
        }
    }
}

fn event(w: &Shared, e: &RawEvent<'_>) -> bool {
    // Busy only if macOS calls while mou is posting. Then the event is better passed than lost.
    w.try_borrow_mut().map_or(true, |mut w| w.event(e))
}

const fn no_scroll(mods: Mods) -> ScrollOut {
    const NONE: AxisOut = AxisOut { lines: 0, points: 0, exact: 0.0 };
    ScrollOut { vertical: NONE, horizontal: NONE, continuous: false, phase: None, momentum: false, mods }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mou_core::types::Rect;
    use std::sync::Mutex;

    fn display(id: u32, name: &str, x: f64) -> Display {
        let frame = Rect { x, y: 0.0, w: 100.0, h: 100.0 };
        Display { id, name: name.into(), frame, usable: frame }
    }

    #[test]
    fn a_moving_pointer_is_looked_up_now_and_then_and_where_it_stops() {
        let (actions, _a) = channel();
        let (hover, looks) = channel();
        let c =
            mou_core::config::parse("version = 1\n[[rule]]\npointer.focus-follows-pointer = true\n").unwrap();
        let repeat = RepeatTiming { delay: 1, interval: 1 };
        let w = Worker::new(Arc::new(c), repeat, Arc::new(|_| ()), actions, hover);
        let mut w = w.borrow_mut();
        let seen = || {
            let all = looks.try_iter().filter_map(|m| match m {
                hover::Message::Pointer { at, focus } => Some((at.x, focus.is_some())),
                _ => None,
            });
            all.collect::<Vec<_>>()
        };
        let to = |w: &mut Worker, t: Ns, x: f64| {
            w.pointer = Point { x, y: 0.0 };
            w.pointer_moved(t, None);
        };
        for ms in 0..20 {
            to(&mut w, SEC + ms * MS, ms as f64);
        }
        assert_eq!(seen(), [(0.0, true)]);
        w.look_after_moving();
        assert_eq!(seen(), [(19.0, true)], "where it stopped");
        w.look_after_moving();
        assert_eq!(seen(), [], "nothing has moved since");
    }

    #[test]
    fn a_movement_is_followed_until_the_pointer_rests() {
        let (actions, _a) = channel();
        let (hover, looks) = channel();
        let app = "version = 1\n[[rule]]\nwhen.app = \"com.apple.Safari\"\nscroll.vertical.reverse = true\n";
        let config = |more: &str| Arc::new(mou_core::config::parse(&format!("{app}{more}")).unwrap());
        let repeat = RepeatTiming { delay: 1, interval: 1 };
        let w = Worker::new(config(""), repeat, Arc::new(|_| ()), actions, hover);
        let mut w = w.borrow_mut();
        let _ = looks.try_iter().count();
        let seen = || {
            let all = looks.try_iter().filter_map(|m| match m {
                hover::Message::Pointer { at, .. } => Some(at.x),
                _ => None,
            });
            all.collect::<Vec<_>>()
        };
        let at = |x: f64| Some(Point { x, y: 0.0 });
        w.pointer = Point { x: 1.0, y: 0.0 };
        w.pointer_moved(SEC, None);
        w.begin_following();
        assert_eq!((w.follow, seen()), (Follow::Begun, vec![1.0]));
        w.follow_to(SEC, at(1.0));
        assert_eq!((w.follow, seen()), (Follow::Asking(SEC), vec![]));
        let t = SEC + 50 * MS;
        w.follow_to(t, at(9.0));
        assert_eq!((w.follow, seen()), (Follow::Asking(t), vec![9.0]));
        // A click tells the place, too, but only a look tells the app.
        w.set_pointer(Point { x: 12.0, y: 0.0 });
        w.follow_to(t + 50 * MS, at(12.0));
        assert_eq!(seen(), [12.0]);
        w.follow_to(t + 340 * MS, at(12.0));
        assert_eq!(w.follow, Follow::Asking(t + 50 * MS));
        w.follow_to(t + 350 * MS, at(12.0));
        assert_eq!((w.follow, seen()), (Follow::Waiting, vec![]));

        // Focus follows the pointer: every movement counts.
        w.configure(config("[[rule]]\npointer.focus-follows-pointer = true\n"));
        w.begin_following();
        assert_eq!(w.follow, Follow::Waiting);
    }

    #[test]
    fn a_rule_for_a_display_works_at_once() {
        let told: Arc<Mutex<Vec<News>>> = Arc::default();
        let t = told.clone();
        let (actions, _a) = channel();
        let (hover, _h) = channel();
        let plain = Arc::new(Config::default());
        let repeat = RepeatTiming { delay: 1, interval: 1 };
        let w = Worker::new(plain, repeat, Arc::new(move |n| t.lock().unwrap().push(n)), actions, hover);
        let mut w = w.borrow_mut();
        // Far away from where the pointer of this Mac can be.
        w.displays = vec![display(1, "A", 100_000.0), display(2, "B", 100_100.0)];
        let (a, b) = (Point { x: 100_050.0, y: 50.0 }, Point { x: 100_150.0, y: 50.0 });
        w.set_pointer(a);
        w.set_pointer(b);
        assert!(told.lock().unwrap().is_empty(), "no rule asks for it");
        assert_eq!(w.engine.context().display.as_deref(), Some("B"));

        let c = mou_core::config::parse("version = 1\n[[rule]]\nwhen.display = \"B\"\n").unwrap();
        w.configure(Arc::new(c));
        w.set_pointer(a);
        w.set_pointer(b);
        assert_eq!(w.engine.context().display.as_deref(), Some("B"));
        let told = told.lock().unwrap();
        assert!(matches!(told.last(), Some(News::Display(Some(d))) if **d == *"B"), "{told:?}");
    }
}
