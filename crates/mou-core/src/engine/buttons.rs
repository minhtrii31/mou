//! Buttons: the press ledger, gestures, debouncing, auto scroll, and movement to scrolling.

use super::{CHORD_WINDOW, Effect, Engine, Event, KeyState, Release, Verdict};
use crate::action::{Action, Command};
use crate::config::{AutoScrollMode, BackForward, DebounceMode, Mapping, MoveScroll};
use crate::engine::scroll::PixelOut;
use crate::resolve::Resolved;
use crate::trigger::{Input, Trigger};
use crate::types::{Button, DeviceId, DeviceKind, Dir, MS, Mods, Ns, Point};
use std::sync::Arc;

/// Moving this far turns a withheld press into a normal drag, if it has no swipes.
const DRAG_SLOP: f64 = 8.0;
/// Around the start of auto scroll nothing moves.
const AUTO_DEAD_ZONE: f64 = 10.0;

/// One button that is physically down, and what mou did about it.
#[derive(Clone, Debug)]
pub(super) struct Press {
    device: Option<DeviceId>,
    inferred: bool,
    /// As the device reported it.
    physical: Button,
    /// After swapping left and right.
    button: Button,
    pos: Point,
    clicks: u8,
    mods: Mods,
    set: Arc<Resolved>,
    fate: Fate,
    /// The release was seen, but it may be a contact bounce.
    release_at: Option<Ns>,
}

#[derive(Clone, Debug)]
enum Fate {
    /// An app saw this button go down. `synthetic` if mou posted that itself.
    Passed {
        button: Button,
        synthetic: bool,
    },
    /// Part of a [`Candidate`]; no app has seen it.
    Candidate,
    /// Used up. Its release is nobody's business.
    Owned,
    /// Keys are held down for it.
    Keys {
        action: Action,
        repeat_at: Option<Ns>,
    },
    Repeating {
        action: Action,
        next: Ns,
    },
    AutoScroll,
    MoveScroll {
        used: bool,
    },
    /// Moves through spaces.
    Dock,
    SlowPointer,
}

/// A press that is over, but whose second one may follow.
#[derive(Clone, Debug)]
pub(super) struct Again {
    press: Press,
    mapping: Box<Mapping>,
    until: Ns,
}

impl Press {
    pub(super) fn affects_motion(&self) -> bool {
        !matches!(self.fate, Fate::Passed { button, .. } if button == self.physical)
    }

    fn is(&self, device: Option<DeviceId>, physical: Button) -> bool {
        self.device == device && self.physical == physical
    }
}

/// Buttons that are down while mou still finds out what they mean.
#[derive(Clone, Debug)]
pub(super) struct Candidate {
    device: Option<DeviceId>,
    /// Sorted.
    pub(super) members: Vec<Button>,
    pub(super) pos: Point,
    clicks: u8,
    mods: Mods,
    pub(super) set: Arc<Resolved>,
    pub(super) travel: Point,
    stage: Stage,
}

#[derive(Clone, Debug)]
enum Stage {
    /// More buttons may join.
    Chord {
        until: Ns,
    },
    Armed {
        mapping: Option<Box<Mapping>>,
        long_at: Option<Ns>,
    },
}

/// A running auto scroll.
#[derive(Clone, Debug)]
pub(super) struct Auto {
    device: Option<DeviceId>,
    origin: Point,
    current: Point,
    speed: f64,
    mode: AutoScrollMode,
    held: bool,
    moved: bool,
    last_frame: Option<Ns>,
    out: PixelOut,
}

impl Auto {
    pub(super) fn is_running(&self) -> bool {
        // In click mode nothing scrolls until the button is up again.
        !(self.held && self.mode == AutoScrollMode::Toggle)
    }
}

fn single_matches(t: &Trigger, b: Button, mods: Mods) -> bool {
    t.mods == mods && t.hold.is_empty() && t.input == Input::Buttons(vec![b])
}

fn hold_fits(m: &Mapping, held: &[Button]) -> bool {
    m.trigger.hold.iter().all(|b| held.contains(b))
}

impl Engine {
    // ---- press ----

    pub(super) fn down(&mut self, ev: &Event, physical: Button, clicks: u8, inferred: bool) -> Verdict {
        let set = self.settings(ev.device);
        if let Some(i) = self.presses.iter().position(|p| p.is(ev.device, physical)) {
            if self.presses[i].release_at.take().is_some() {
                // The contact opened only for a moment.
                return Verdict::Drop;
            }
            // Its release got lost. Close it before starting over.
            let verdict = self.finish(i);
            // A trackpad press that mou never touched is none of its business.
            if verdict != Verdict::Pass || !self.is_trackpad(ev.device) {
                self.post(verdict, physical, ev);
            }
        }
        let button = match physical {
            Button::LEFT if set.swap_left_right => Button::RIGHT,
            Button::RIGHT if set.swap_left_right => Button::LEFT,
            b => b,
        };
        let mut press = Press {
            device: ev.device,
            inferred,
            physical,
            button,
            pos: ev.pos,
            clicks,
            mods: ev.mods,
            set: set.clone(),
            fate: Fate::Owned,
            release_at: None,
        };
        if set.debounce_mode == DebounceMode::Fast
            && self.debounces(&set, physical)
            && self
                .last_up
                .get(&(ev.device, physical))
                .is_some_and(|&t| ev.t.saturating_sub(t) < set.debounce)
        {
            self.presses.push(press);
            return Verdict::Drop;
        }

        // Whoever clicks means what is under the pointer now, so the page has to rest.
        self.stop_flows(None);
        self.question = None;
        self.acting = ev.device;
        if self.end_drag_lock(None) {
            // This press only lets the locked button go.
            self.presses.push(press);
            return Verdict::Drop;
        }
        if let Some(a) = self.again.take() {
            if a.press.is(ev.device, physical)
                && a.press.mods == ev.mods
                && hold_fits(&a.mapping, &self.held(ev.device, &[]))
            {
                self.presses.push(press);
                if let Some(action) = &a.mapping.double {
                    self.perform(action, ev.pos, 1);
                }
                return Verdict::Drop;
            }
            self.click_late(&a);
        }
        if self.auto.is_some() {
            self.stop_auto();
            self.presses.push(press);
            return Verdict::Drop;
        }
        if let Some(a) = set.auto_scroll.as_ref().filter(|a| single_matches(&a.trigger, button, ev.mods)) {
            press.fate = Fate::AutoScroll;
            self.presses.push(press);
            self.start_auto(ev.device, ev.pos, a.mode, a.speed, true);
            return Verdict::Drop;
        }
        if matches!(&set.move_scroll, MoveScroll::Hold(t) if single_matches(t, button, ev.mods)) {
            press.fate = Fate::MoveScroll { used: false };
            self.presses.push(press);
            return Verdict::Drop;
        }

        press.fate = Fate::Candidate;
        self.presses.push(press);
        self.gesture_down(ev, &set, button, clicks)
    }

    fn is_trackpad(&self, device: Option<DeviceId>) -> bool {
        device.and_then(|d| self.devices.get(&d)).is_some_and(|i| i.kind == DeviceKind::Trackpad)
    }

    fn debounces(&self, set: &Resolved, physical: Button) -> bool {
        set.debounce > 0 && (set.debounce_buttons.is_empty() || set.debounce_buttons.contains(&physical))
    }

    /// Buttons of this device that are down, except `without`.
    pub(super) fn held(&self, device: Option<DeviceId>, without: &[Button]) -> Vec<Button> {
        self.presses
            .iter()
            .filter(|p| {
                let busy = matches!(p.fate, Fate::AutoScroll | Fate::MoveScroll { .. } | Fate::Dock);
                p.device == device && !busy
            })
            .map(|p| p.button)
            .filter(|b| !without.contains(b))
            .collect()
    }

    fn gesture_down(&mut self, ev: &Event, set: &Arc<Resolved>, button: Button, clicks: u8) -> Verdict {
        let waiting = self
            .candidates
            .iter()
            .position(|c| c.device == ev.device && matches!(c.stage, Stage::Chord { .. }));
        if let Some(i) = waiting {
            let mut members = self.candidates[i].members.clone();
            members.push(button);
            members.sort();
            let held = self.held(ev.device, &members);
            let c = &self.candidates[i];
            let fits = |m: &&Mapping| {
                m.trigger.mods == c.mods
                    && members.iter().all(|b| m.trigger.buttons().contains(b))
                    && hold_fits(m, &held)
            };
            let longest = c.set.mappings.iter().filter(fits).map(|m| m.trigger.buttons().len()).max();
            if let Some(longest) = longest {
                let complete = longest == members.len();
                self.candidates[i].members = members;
                if complete {
                    self.arm(i, ev.t);
                }
                return Verdict::Drop;
            }
            // This button does not belong to the chord, so the chord is over.
            self.arm(i, ev.t);
        }

        let held = self.held(ev.device, &[button]);
        let in_chord = set.mappings.iter().any(|m| {
            m.trigger.buttons().len() > 1
                && m.trigger.buttons().contains(&button)
                && m.trigger.mods == ev.mods
                && hold_fits(m, &held)
        });
        let c = Candidate {
            device: ev.device,
            members: vec![button],
            pos: ev.pos,
            clicks,
            mods: ev.mods,
            set: set.clone(),
            travel: Point::default(),
            stage: Stage::Chord { until: ev.t + CHORD_WINDOW },
        };
        if !in_chord && !Self::is_prefix(&c) && Self::best_mapping(&c, &held).is_none() {
            // Nothing is mapped to it: the common case, and the event itself can be used.
            let i = self.presses.len() - 1;
            return self.pass_press(i, true);
        }
        self.candidates.push(c);
        if in_chord {
            return Verdict::Drop;
        }
        let i = self.candidates.len() - 1;
        if let Some(b) = self.direct_remap(i, &held) {
            // Button to button: change the event instead of posting a new one.
            self.candidates.remove(i);
            let p = self.presses.last_mut().expect("the press was just added");
            p.fate = Fate::Passed { button: b, synthetic: false };
            return Verdict::Button(b);
        }
        self.arm(i, ev.t);
        Verdict::Drop
    }

    /// The other button, if this press does nothing but become that button.
    fn direct_remap(&self, i: usize, held: &[Button]) -> Option<Button> {
        let c = &self.candidates[i];
        let m = Self::best_mapping(c, held)?;
        match m.press {
            Some(Action::Button(b))
                if !m.repeat
                    && m.trigger.hold.is_empty()
                    && !Self::is_prefix(c)
                    && c.members[0].is_standard()
                    && c.mods.is_empty() =>
            {
                Some(b)
            }
            _ => None,
        }
    }

    /// Whether another button or the wheel can be combined with holding this one. The left button is never
    /// kept from apps for that, because dragging must keep working.
    fn is_prefix(c: &Candidate) -> bool {
        c.members.len() == 1
            && c.members[0] != Button::LEFT
            && c.set.mappings.iter().any(|m| m.trigger.hold.contains(&c.members[0]))
    }

    /// The mapping for exactly these buttons. The one that needs the most held buttons wins.
    fn best_mapping<'a>(c: &'a Candidate, held: &[Button]) -> Option<&'a Mapping> {
        c.set
            .mappings
            .iter()
            .filter(|m| m.trigger.buttons() == c.members && m.trigger.mods == c.mods && hold_fits(m, held))
            .max_by_key(|m| m.trigger.hold.len())
    }

    /// No more buttons can join: decide what the candidate is.
    fn arm(&mut self, i: usize, t: Ns) {
        let c = &self.candidates[i];
        let held = self.held(c.device, &c.members);
        let mapping = Self::best_mapping(c, &held).cloned();
        let prefix = Self::is_prefix(c);
        let device = c.device;
        if let Some(m) = &mapping {
            let hold = m.trigger.hold.clone();
            self.use_up(device, &hold);
        }
        // Using up the held buttons may have moved this one. Each device has at most one waiting chord.
        let waits = |c: &Candidate| c.device == device && matches!(c.stage, Stage::Chord { .. });
        let Some(i) = self.candidates.iter().position(waits) else { return };
        match mapping {
            None if !prefix => {
                let c = self.candidates.remove(i);
                for p in self.press_indexes(&c) {
                    let verdict = self.pass_press(p, false);
                    debug_assert_eq!(verdict, Verdict::Drop);
                }
            }
            Some(Mapping { press: Some(action), repeat, .. }) if !prefix => {
                let c = self.candidates.remove(i);
                self.begin_press(&c, &action, repeat, t);
            }
            mapping => {
                let long_at = mapping
                    .as_ref()
                    .filter(|m| m.long.is_some())
                    .map(|_| t + self.candidates[i].set.long_press);
                self.candidates[i].stage = Stage::Armed { mapping: mapping.map(Box::new), long_at };
            }
        }
    }

    fn press_indexes(&self, c: &Candidate) -> Vec<usize> {
        (0..self.presses.len())
            .filter(|&i| {
                let p = &self.presses[i];
                p.device == c.device && c.members.contains(&p.button) && matches!(p.fate, Fate::Candidate)
            })
            .collect()
    }

    /// Lets the press reach the app. With `direct`, the event itself is used.
    fn pass_press(&mut self, i: usize, direct: bool) -> Verdict {
        let p = &self.presses[i];
        let (button, pos, clicks, mods) = (p.button, p.pos, p.clicks, p.mods);
        if self.navigates(&self.presses[i]) {
            self.presses[i].fate = Fate::Owned;
            self.effects.push(Effect::Navigate { forward: button == Button::FORWARD });
            return Verdict::Drop;
        }
        let direct = direct && button.is_standard();
        self.presses[i].fate = Fate::Passed { button, synthetic: !direct };
        if !direct {
            if button.is_standard() {
                self.effects.push(Effect::Button { button, down: true, pos, clicks, mods });
            }
            Verdict::Drop
        } else if button == self.presses[i].physical {
            Verdict::Pass
        } else {
            Verdict::Button(button)
        }
    }

    /// Whether back or forward has to be sent as a swipe.
    fn navigates(&self, p: &Press) -> bool {
        let wanted = match p.button {
            Button::BACK => matches!(p.set.back_forward, BackForward::Both | BackForward::Back),
            Button::FORWARD => matches!(p.set.back_forward, BackForward::Both | BackForward::Forward),
            _ => false,
        };
        wanted && p.mods.is_empty() && self.app_wants_swipe()
    }

    fn native_click(&mut self, p: &Press) {
        if self.navigates(p) {
            self.effects.push(Effect::Navigate { forward: p.button == Button::FORWARD });
        } else {
            self.click(p.button, p.pos, p.clicks, p.mods);
        }
    }

    // ---- double press ----

    /// No second press came: it was a normal short press.
    fn click_late(&mut self, a: &Again) {
        self.acting = a.press.device;
        match a.mapping.click.as_ref().filter(|c| **c != Action::Default) {
            Some(action) => self.perform(action, a.press.pos, 1),
            None => self.native_click(&a.press),
        }
    }

    pub(super) fn again_deadline(&self) -> Option<Ns> {
        self.again.as_ref().map(|a| a.until)
    }

    pub(super) fn again_timer(&mut self, t: Ns) {
        if let Some(a) = self.again.take_if(|a| a.until <= t) {
            self.click_late(&a);
        }
    }

    /// Starts a `press` action. The first member keeps it; the others are only swallowed.
    fn begin_press(&mut self, c: &Candidate, action: &Action, repeat: bool, t: Ns) {
        let indexes = self.press_indexes(c);
        for &i in &indexes {
            self.presses[i].fate = Fate::Owned;
        }
        let Some(&first) = indexes.first() else { return };
        self.acting = c.device;
        self.presses[first].fate = match action {
            Action::Command(Command::SlowPointer) => {
                self.slow_pointer(c.device, true);
                Fate::SlowPointer
            }
            Action::Button(b) if !repeat => {
                self.effects.push(Effect::Button {
                    button: *b,
                    down: true,
                    pos: c.pos,
                    clicks: c.clicks,
                    mods: Mods::NONE,
                });
                Fate::Passed { button: *b, synthetic: true }
            }
            Action::Keys(k) => {
                self.effects.push(Effect::Keys { combo: k.clone(), state: KeyState::Down });
                Fate::Keys { action: action.clone(), repeat_at: repeat.then_some(t + self.repeat.delay) }
            }
            Action::Default | Action::Nothing => Fate::Owned,
            _ => {
                self.perform(action, c.pos, c.clicks);
                if repeat {
                    Fate::Repeating { action: action.clone(), next: t + self.repeat.delay }
                } else {
                    Fate::Owned
                }
            }
        };
    }

    /// The held buttons were used for something, so their own click must not happen.
    pub(super) fn use_up(&mut self, device: Option<DeviceId>, hold: &[Button]) {
        let mut n = 0;
        while n < self.candidates.len() {
            let c = &self.candidates[n];
            if c.device == device && c.members.iter().any(|b| hold.contains(b)) {
                let c = self.candidates.remove(n);
                self.own(&c);
            } else {
                n += 1;
            }
        }
    }

    fn own(&mut self, c: &Candidate) {
        for i in self.press_indexes(c) {
            self.presses[i].fate = Fate::Owned;
        }
    }

    // ---- release ----

    /// A late mouse ID can disagree with a guess on down. Finish the original
    /// mapping only if there is a single possible owner. A trackpad stays separate.
    pub(super) fn press_device(&self, physical: Button, known: Option<DeviceId>) -> Option<DeviceId> {
        let mut same = self.presses.iter().filter(|p| p.physical == physical && p.release_at.is_none());
        let Some(press) = same.next() else { return known };
        if same.next().is_some() {
            return known;
        }
        if let Some(id) = known {
            let mouse = self.devices.get(&id).is_some_and(|info| info.kind == DeviceKind::Mouse);
            if !press.inferred || !mouse {
                return known;
            }
        }
        press.device
    }

    pub(super) fn up(&mut self, ev: &Event, physical: Button) -> Verdict {
        let exact = self.presses.iter().position(|p| p.is(ev.device, physical));
        // A press with no identity can still get a named release. Never take another
        // known device's press, even if it is the only one with this button down.
        let found = exact.or_else(|| self.presses.iter().position(|p| p.is(None, physical)));
        let Some(i) = found else { return Verdict::Pass };
        let p = &mut self.presses[i];
        self.last_up.insert((p.device, physical), ev.t);
        let steady = p.set.debounce_mode == DebounceMode::Steady
            && p.set.debounce > 0
            && (p.set.debounce_buttons.is_empty() || p.set.debounce_buttons.contains(&physical));
        if steady {
            p.release_at.get_or_insert(ev.t + p.set.debounce);
            return Verdict::Drop;
        }
        self.finish(i)
    }

    /// Ends a press according to what mou did when it began. The current settings do not matter.
    fn finish(&mut self, i: usize) -> Verdict {
        let p = self.presses.remove(i);
        self.switcher_released(p.device, p.button);
        match &p.fate {
            Fate::Owned | Fate::Repeating { .. } => Verdict::Drop,
            Fate::Passed { button, synthetic } => {
                if *synthetic {
                    if button.is_standard() {
                        self.effects.push(Effect::Button {
                            button: *button,
                            down: false,
                            pos: p.pos,
                            clicks: p.clicks,
                            mods: p.mods,
                        });
                    }
                    Verdict::Drop
                } else if *button == p.physical {
                    Verdict::Pass
                } else {
                    Verdict::Button(*button)
                }
            }
            Fate::Keys { action, .. } => {
                if let Action::Keys(k) = action {
                    self.effects.push(Effect::Keys { combo: k.clone(), state: KeyState::Up });
                }
                Verdict::Drop
            }
            Fate::AutoScroll => {
                self.auto_scroll_up(p);
                Verdict::Drop
            }
            Fate::Dock => {
                self.end_dock_drag(Some((p.device, p.button)), false);
                Verdict::Drop
            }
            Fate::SlowPointer => {
                self.slow_pointer(p.device, false);
                Verdict::Drop
            }
            Fate::MoveScroll { used } => {
                if !used {
                    self.native_click(&p);
                }
                Verdict::Drop
            }
            Fate::Candidate => {
                self.candidate_up(p);
                Verdict::Drop
            }
        }
    }

    fn candidate_up(&mut self, p: Press) {
        let Some(i) =
            self.candidates.iter().position(|c| c.device == p.device && c.members.contains(&p.button))
        else {
            return;
        };
        let c = self.candidates.remove(i);
        let mapping = match &c.stage {
            Stage::Armed { mapping, .. } => mapping.as_deref().cloned(),
            Stage::Chord { .. } => {
                let held = self.held(c.device, &c.members);
                Self::best_mapping(&c, &held).cloned()
            }
        };
        let click = mapping.as_ref().and_then(|m| m.press.as_ref().or(m.click.as_ref()));
        if let Some(m) = &mapping {
            let hold = m.trigger.hold.clone();
            self.use_up(c.device, &hold);
        }
        self.acting = c.device;
        if let Some(m) = mapping.as_ref().filter(|m| m.double.is_some()) {
            let until = self.now + c.set.double_press;
            self.again = Some(Again { press: p, mapping: Box::new(m.clone()), until });
            return;
        }
        match click {
            Some(a) if *a != Action::Default => {
                self.perform(a, c.pos, c.clicks);
                self.own(&c);
            }
            _ if c.members.len() == 1 => self.native_click(&p),
            _ if mapping.is_some() => self.own(&c),
            _ => {
                // An unfinished chord: every button gets its normal meaning back.
                for i in self.press_indexes(&c) {
                    self.pass_press(i, false);
                }
                self.native_click(&p);
            }
        }
    }

    /// Carries out a verdict that has no event to apply to.
    fn post(&mut self, verdict: Verdict, physical: Button, ev: &Event) {
        let button = match verdict {
            Verdict::Pass => physical,
            Verdict::Button(b) => b,
            _ => return,
        };
        if button.is_standard() {
            self.effects.push(Effect::Button { button, down: false, pos: ev.pos, clicks: 1, mods: ev.mods });
        }
    }

    pub(super) fn release_buttons(&mut self, t: Ns, why: Release) {
        self.question = None;
        self.now = t;
        let of = match why {
            Release::Gone(d) => Some(d),
            Release::Stop => None,
        };
        let mine = |d: Option<DeviceId>| of.is_none() || d == of;
        self.again.take_if(|a| mine(a.press.device));
        self.end_drag_lock(of);
        if self.switcher_device().is_some_and(mine) {
            self.close_switcher();
        }
        if self.dock_device().is_some_and(mine) {
            self.end_dock_drag(None, true);
        }
        if self.slow.is_some_and(mine) {
            self.slow_pointer(None, false);
        }
        let mut i = 0;
        while i < self.presses.len() {
            let p = &self.presses[i];
            if matches!(why, Release::Gone(d) if p.device != Some(d)) {
                i += 1;
                continue;
            }
            if matches!(p.fate, Fate::AutoScroll | Fate::MoveScroll { .. } | Fate::Candidate) {
                // Not even started: forget it instead of clicking.
                self.presses[i].fate = Fate::Owned;
            }
            let (physical, pos, release_seen) =
                (self.presses[i].physical, self.presses[i].pos, self.presses[i].release_at.is_some());
            let verdict = self.finish(i);
            if verdict == Verdict::Pass && why == Release::Stop && !release_seen {
                // The button is still down, and the app will see the real release.
                continue;
            }
            let ev = Event { t, device: None, mods: Mods::NONE, pos, kind: super::Kind::Mods };
            self.post(verdict, physical, &ev);
        }
        match why {
            Release::Gone(d) => self.candidates.retain(|c| c.device != Some(d)),
            Release::Stop => self.candidates.clear(),
        }
        if self.auto.as_ref().is_some_and(|a| match why {
            Release::Gone(d) => a.device == Some(d),
            Release::Stop => true,
        }) {
            self.stop_auto();
        }
    }

    // ---- time ----

    pub(super) fn button_deadline(&self) -> Option<Ns> {
        let presses = self.presses.iter().flat_map(|p| {
            let repeat = match &p.fate {
                Fate::Keys { repeat_at, .. } => *repeat_at,
                Fate::Repeating { next, .. } => Some(*next),
                _ => None,
            };
            [p.release_at, repeat]
        });
        let candidates = self.candidates.iter().map(|c| match &c.stage {
            Stage::Chord { until } => Some(*until),
            Stage::Armed { long_at, .. } => *long_at,
        });
        presses.chain(candidates).flatten().min()
    }

    pub(super) fn button_timer(&mut self, t: Ns) {
        while let Some(i) = self.presses.iter().position(|p| p.release_at.is_some_and(|r| r <= t)) {
            let (physical, pos, mods) = (self.presses[i].physical, self.presses[i].pos, self.presses[i].mods);
            let verdict = self.finish(i);
            let ev = Event { t, device: None, mods, pos, kind: super::Kind::Mods };
            self.post(verdict, physical, &ev);
        }
        while let Some(i) =
            self.candidates.iter().position(|c| matches!(c.stage, Stage::Chord { until } if until <= t))
        {
            self.arm(i, t);
        }
        while let Some(i) = self
            .candidates
            .iter()
            .position(|c| matches!(c.stage, Stage::Armed { long_at: Some(at), .. } if at <= t))
        {
            let c = self.candidates.remove(i);
            self.own(&c);
            self.acting = c.device;
            if let Stage::Armed { mapping: Some(m), .. } = &c.stage
                && let Some(a) = &m.long
            {
                self.perform(a, c.pos, c.clicks);
            }
        }
        for i in 0..self.presses.len() {
            // One repeat per call: after a stall, repeats must not pile up.
            let again = match &mut self.presses[i].fate {
                Fate::Keys { action, repeat_at: Some(at) } if *at <= t => {
                    *at = t + self.repeat.interval;
                    action.clone()
                }
                Fate::Repeating { action, next } if *next <= t => {
                    *next = t + self.repeat.interval;
                    action.clone()
                }
                _ => continue,
            };
            let p = &self.presses[i];
            let (pos, clicks) = (p.pos, p.clicks);
            self.acting = p.device;
            match again {
                Action::Keys(combo) => self.effects.push(Effect::Keys { combo, state: KeyState::Repeat }),
                other => self.perform(&other, pos, clicks),
            }
        }
    }

    // ---- movement ----

    pub(super) fn moved(&mut self, ev: &Event, dx: f64, dy: f64, drag: Option<Button>) -> Verdict {
        if let Some(a) = &mut self.auto {
            a.current = ev.pos;
            a.moved |= a.origin.distance(ev.pos) > AUTO_DEAD_ZONE;
        }

        let holding = self
            .presses
            .iter()
            .position(|p| p.device == ev.device && matches!(p.fate, Fate::MoveScroll { .. }));
        let set = holding.map(|i| self.presses[i].set.clone()).or_else(|| {
            self.any_always_move_scroll
                .then(|| self.settings(ev.device))
                .filter(|s| s.move_scroll == MoveScroll::Always)
        });
        if let Some(set) = set {
            let anchor = if let Some(i) = holding {
                self.presses[i].fate = Fate::MoveScroll { used: true };
                self.presses[i].pos
            } else {
                // At a screen edge the pointer moves less than `dx` says, so remember the place.
                match self.move_anchor {
                    Some((t, p)) if ev.t.saturating_sub(t) < 100 * MS => p,
                    _ => Point::new(ev.pos.x - dx, ev.pos.y - dy),
                }
            };
            self.move_anchor = Some((ev.t, anchor));
            let k = set.move_scroll_speed * if set.move_scroll_reverse { 1.0 } else { -1.0 };
            if let Some(s) = self.move_scroll.take(dy * k, dx * k, Mods::NONE) {
                self.effects.push(Effect::Scroll(s));
            }
            self.effects.push(Effect::Warp(anchor));
            return Verdict::Drop;
        }

        if self.dock_moved(ev, dx, dy) || self.track_gestures(ev, dx, dy) {
            return Verdict::Drop;
        }
        if self.lock.is_some() {
            return Verdict::Drag(Button::LEFT);
        }

        let Some(drag) = drag else { return Verdict::Pass };
        let as_passed = |p: &Press| match p.fate {
            Fate::Passed { button, .. } => Some(button),
            _ => None,
        };
        let Some(p) = self.presses.iter().find(|p| p.is(ev.device, drag)) else { return Verdict::Pass };
        match as_passed(p)
            .or_else(|| self.presses.iter().filter(|p| p.device == ev.device).find_map(as_passed))
        {
            Some(b) if b == drag => Verdict::Pass,
            Some(b) if b.is_standard() => Verdict::Drag(b),
            _ => Verdict::Move,
        }
    }

    /// Follows swipes. Returns true if the pointer is locked in place.
    fn track_gestures(&mut self, ev: &Event, dx: f64, dy: f64) -> bool {
        let mut locked = false;
        let mut n = 0;
        while n < self.candidates.len() {
            let c = &mut self.candidates[n];
            if c.device != ev.device {
                n += 1;
                continue;
            }
            c.travel.x += dx;
            c.travel.y += dy;
            let Stage::Armed { mapping, .. } = &c.stage else {
                n += 1;
                continue;
            };
            let swipes = mapping.as_deref().is_some_and(Mapping::has_swipe);
            let drags = mapping.as_deref().is_some_and(|m| m.drag.is_some());
            if drags {
                if c.travel.x.hypot(c.travel.y) >= DRAG_SLOP {
                    let c = self.candidates.remove(n);
                    self.own(&c);
                    let button = c.members[0];
                    if let Some(p) =
                        self.presses.iter_mut().find(|p| p.device == c.device && p.button == button)
                    {
                        p.fate = Fate::Dock;
                    }
                    self.start_dock_drag(ev, &c);
                    locked = true;
                    continue;
                }
            } else if swipes {
                if c.set.swipe_locks_pointer {
                    locked = true;
                    let origin = c.pos;
                    self.effects.push(Effect::Warp(origin));
                }
                let c = &self.candidates[n];
                let (major, minor) =
                    (c.travel.x.abs().max(c.travel.y.abs()), c.travel.x.abs().min(c.travel.y.abs()));
                // A diagonal is ambiguous, so wait until it is clear.
                if major >= c.set.swipe_distance && minor <= major * 0.75 {
                    let c = self.candidates.remove(n);
                    self.own(&c);
                    let dir = if c.travel.x.abs() > c.travel.y.abs() {
                        if c.travel.x > 0.0 { Dir::Right } else { Dir::Left }
                    } else if c.travel.y > 0.0 {
                        Dir::Down
                    } else {
                        Dir::Up
                    };
                    let Stage::Armed { mapping: Some(m), .. } = &c.stage else { continue };
                    let action = match dir {
                        Dir::Up => &m.swipe_up,
                        Dir::Down => &m.swipe_down,
                        Dir::Left => &m.swipe_left,
                        Dir::Right => &m.swipe_right,
                    };
                    self.acting = c.device;
                    if let Some(a) = action {
                        self.perform(a, c.pos, c.clicks);
                    }
                    continue;
                }
            } else {
                // Only a normal click is possible besides holding, so dragging means the normal button.
                let plain = mapping
                    .as_ref()
                    .is_none_or(|m| m.press.is_none() && matches!(m.click, None | Some(Action::Default)));
                if plain && c.members.len() == 1 && c.travel.x.hypot(c.travel.y) > DRAG_SLOP {
                    let c = self.candidates.remove(n);
                    for i in self.press_indexes(&c) {
                        self.pass_press(i, false);
                    }
                    continue;
                }
            }
            n += 1;
        }
        locked
    }

    // ---- auto scroll ----

    fn start_auto(
        &mut self,
        device: Option<DeviceId>,
        pos: Point,
        mode: AutoScrollMode,
        speed: f64,
        held: bool,
    ) {
        self.auto = Some(Auto {
            device,
            origin: pos,
            current: pos,
            speed,
            mode,
            held,
            moved: false,
            last_frame: None,
            out: PixelOut::default(),
        });
        if !(held && mode == AutoScrollMode::Toggle) {
            self.effects.push(Effect::AutoScrollMark(Some(pos)));
        }
    }

    pub(super) fn stop_auto(&mut self) {
        if self.auto.take().is_some() {
            self.effects.push(Effect::AutoScrollMark(None));
        }
    }

    fn auto_scroll_up(&mut self, p: Press) {
        let Some(a) = &self.auto else { return };
        let (mode, moved, speed) = (a.mode, a.moved, a.speed);
        let toggles = match mode {
            AutoScrollMode::Hold => false,
            AutoScrollMode::Toggle => true,
            AutoScrollMode::Both => !moved,
        };
        self.stop_auto();
        if !toggles {
            if !moved {
                self.native_click(&p);
            }
            return;
        }
        if p.set.auto_scroll.as_ref().is_some_and(|a| a.spare_links) {
            self.next_question = self.next_question.wrapping_add(1);
            self.effects.push(Effect::AskPressable { id: self.next_question, pos: p.pos });
            self.question = Some((self.next_question, p));
        } else {
            self.start_auto(p.device, p.pos, mode, speed, false);
        }
    }

    /// The answer to [`Effect::AskPressable`].
    pub fn pressable(&mut self, id: u32, yes: bool) {
        let Some((_, p)) = self.question.take_if(|(q, _)| *q == id) else { return };
        if yes {
            self.native_click(&p);
        } else if let Some(a) = &p.set.auto_scroll {
            self.start_auto(p.device, p.pos, a.mode, a.speed, false);
        }
    }

    pub(super) fn auto_frame(&mut self, t: Ns) {
        let Some(a) = self.auto.as_mut().filter(|a| a.is_running()) else { return };
        let dt = a.last_frame.map_or(0.0, |l| t.saturating_sub(l).min(100 * MS) as f64 / 1e9);
        a.last_frame = Some(t);
        let velocity = |d: f64| {
            let beyond = (d.abs() - AUTO_DEAD_ZONE).max(0.0) / 10.0;
            (beyond.powf(1.5) * 60.0 * a.speed.abs()).min(12_000.0).copysign(-d * a.speed)
        };
        let v = velocity(a.current.y - a.origin.y);
        let h = velocity(a.current.x - a.origin.x);
        if let Some(s) = a.out.take(v * dt, h * dt, Mods::NONE) {
            self.effects.push(Effect::Scroll(s));
        }
    }
}
