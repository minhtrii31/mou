//! What goes on after the event that started it: a locked drag, the open app switcher, a swipe through
//! spaces, a slow pointer.

use super::buttons::Candidate;
use super::{Apps, DockSwipe, Effect, Engine, Event, Phase, SWIPE_APPS};
use crate::action::{Action, Command};
use crate::config::app_matches;
use crate::trigger::Trigger;
use crate::types::{Button, DeviceId, MS, Mods, Ns, Point};

/// Moving this far with the button held is one whole space.
const SPACE_TRAVEL: f64 = 900.0;
/// Without a button or key that holds it open, the app switcher closes after this time.
const SWITCHER_PAUSE: Ns = 700 * MS;
/// The speed at the end of a swipe comes from the movement in about this time.
const SPEED_WINDOW: f64 = 0.04;

/// The left button stays down for the apps although no finger is on it.
#[derive(Clone, Copy, Debug)]
pub(super) struct DragLock {
    pub(super) device: Option<DeviceId>,
}

/// Three-finger swipe, played by a button and the movement of the mouse.
#[derive(Clone, Copy, Debug)]
pub(super) struct DockDrag {
    device: Option<DeviceId>,
    button: Button,
    origin: Point,
    way: Way,
    last: Ns,
}

/// Decided by the first movement.
#[derive(Clone, Copy, Debug)]
enum Way {
    Sideways {
        progress: f64,
        speed: f64,
    },
    Vertical {
        at: f64,
        /// The farthest point since it opened.
        turn: f64,
        open: Option<Command>,
        step: f64,
    },
}

/// The app switcher is open.
#[derive(Clone, Debug)]
pub(super) struct Switcher {
    device: Option<DeviceId>,
    /// It closes when one of these is let go.
    hold: Vec<Button>,
    mods: Mods,
    until: Option<Ns>,
}

impl Engine {
    // ---- locked drag ----

    pub(super) fn start_drag_lock(&mut self, pos: Point) {
        if self.end_drag_lock(None) {
            return;
        }
        self.lock = Some(DragLock { device: self.acting });
        self.effects.push(Effect::Button {
            button: Button::LEFT,
            down: true,
            pos,
            clicks: 1,
            mods: Mods::NONE,
        });
    }

    /// Lets the left button go. With a device, only if that device holds it. Returns whether it was held.
    pub(super) fn end_drag_lock(&mut self, of: Option<DeviceId>) -> bool {
        if self.lock.take_if(|l| of.is_none() || l.device == of).is_none() {
            return false;
        }
        // The poster puts a release where the pointer is.
        let (button, pos) = (Button::LEFT, Point::default());
        self.effects.push(Effect::Button { button, down: false, pos, clicks: 1, mods: Mods::NONE });
        true
    }

    // ---- back and forward ----

    pub(super) fn app_wants_swipe(&self) -> bool {
        self.context.app.as_ref().is_some_and(|a| SWIPE_APPS.iter().any(|s| app_matches(s, a)))
    }

    /// Goes back or forward in the way the app under the pointer understands.
    pub(super) fn go(&mut self, forward: bool, pos: Point) {
        if self.app_wants_swipe() {
            self.effects.push(Effect::Navigate { forward });
        } else {
            self.click(if forward { Button::FORWARD } else { Button::BACK }, pos, 1, Mods::NONE);
        }
    }

    // ---- slow pointer ----

    pub(super) fn slow_pointer(&mut self, device: Option<DeviceId>, on: bool) {
        if on == self.slow.is_some() {
            return;
        }
        let device = if on { device } else { self.slow.unwrap_or(device) };
        self.slow = on.then_some(device);
        self.effects.push(Effect::SlowPointer { device, on });
    }

    // ---- app switcher ----

    pub(super) fn switch_apps(&mut self, ev: &Event, trigger: &Trigger, next: bool) {
        let alone = trigger.hold.is_empty() && trigger.mods.is_empty();
        self.effects.push(Effect::Apps(if next { Apps::Next } else { Apps::Previous }));
        self.switcher = Some(Switcher {
            device: ev.device,
            hold: trigger.hold.clone(),
            mods: trigger.mods,
            until: alone.then_some(ev.t + SWITCHER_PAUSE),
        });
    }

    pub(super) fn close_switcher(&mut self) {
        if self.switcher.take().is_some() {
            self.effects.push(Effect::Apps(Apps::Done));
        }
    }

    /// The switcher needs Command, which mou holds. The user did not press it, so mappings must not see it.
    pub(super) fn hide_switcher_key(&self, ev: &mut Event) {
        if self.switcher.as_ref().is_some_and(|s| !s.mods.has(Mods::CMD)) {
            ev.mods = ev.mods.without(Mods::CMD);
        }
    }

    pub(super) fn switcher_mods(&mut self, now: Mods) {
        if self.switcher.as_ref().is_some_and(|s| !s.mods.is_empty() && now.with(s.mods) != now) {
            self.close_switcher();
        }
    }

    pub(super) fn switcher_released(&mut self, device: Option<DeviceId>, b: Button) {
        if self.switcher.as_ref().is_some_and(|s| s.device == device && s.hold.contains(&b)) {
            self.close_switcher();
        }
    }

    pub(super) fn switcher_device(&self) -> Option<Option<DeviceId>> {
        self.switcher.as_ref().map(|s| s.device)
    }

    pub(super) fn dock_device(&self) -> Option<Option<DeviceId>> {
        self.dock.as_ref().map(|d| d.device)
    }

    pub(super) fn switcher_deadline(&self) -> Option<Ns> {
        self.switcher.as_ref()?.until
    }

    pub(super) fn switcher_timer(&mut self, t: Ns) {
        if self.switcher_deadline().is_some_and(|u| u <= t) {
            self.close_switcher();
        }
    }

    // ---- spaces ----

    pub(super) fn start_dock_drag(&mut self, ev: &Event, c: &Candidate) {
        self.end_dock_drag(None, true);
        let vertical = c.travel.y.abs() > c.travel.x.abs();
        self.dock = Some(DockDrag {
            device: ev.device,
            button: c.members[0],
            origin: c.pos,
            way: if vertical {
                Way::Vertical { at: 0.0, turn: 0.0, open: None, step: c.set.swipe_distance }
            } else {
                Way::Sideways { progress: 0.0, speed: 0.0 }
            },
            last: ev.t,
        });
        if !vertical {
            self.effects.push(Effect::Dock(DockSwipe { phase: Phase::Began, progress: 0.0, speed: 0.0 }));
        }
        self.dock_moved(ev, c.travel.x, c.travel.y);
    }

    /// Returns whether the movement belongs to a swipe.
    pub(super) fn dock_moved(&mut self, ev: &Event, dx: f64, dy: f64) -> bool {
        let Some(d) = self.dock.as_mut().filter(|d| d.device == ev.device) else {
            return false;
        };
        let dt = (ev.t.saturating_sub(d.last) as f64 / 1e9).max(0.001);
        d.last = ev.t;
        let effect = match &mut d.way {
            Way::Sideways { progress, speed } => {
                let step = dx / SPACE_TRAVEL;
                *progress += step;
                *speed += (step / dt - *speed) * (dt / SPEED_WINDOW).min(1.0);
                let now = DockSwipe { phase: Phase::Changed, progress: *progress, speed: *speed };
                (step != 0.0).then_some(Effect::Dock(now))
            }
            // macOS 27 opens Mission Control for a trackpad only, so this is a command at the right moment.
            Way::Vertical { at, turn, open, step } => {
                *at += dy;
                let run = |c| Some(Effect::Run(Action::Command(c)));
                match *open {
                    None if at.abs() >= *step => {
                        let c = if *at < 0.0 { Command::MissionControl } else { Command::AppExpose };
                        (*open, *turn) = (Some(c), *at);
                        run(c)
                    }
                    None => None,
                    Some(c) => {
                        let up = c == Command::MissionControl;
                        *turn = if up { turn.min(*at) } else { turn.max(*at) };
                        // The way back closes it again.
                        if (*at - *turn).abs() >= *step {
                            (*open, *at) = (None, 0.0);
                            run(c)
                        } else {
                            None
                        }
                    }
                }
            }
        };
        let origin = d.origin;
        self.effects.extend(effect);
        self.effects.push(Effect::Warp(origin));
        true
    }

    /// Ends the swipe. macOS keeps a swipe open until it hears this, so it has to come in every case.
    pub(super) fn end_dock_drag(&mut self, of: Option<(Option<DeviceId>, Button)>, cancel: bool) {
        let mine = |d: &mut DockDrag| of.is_none_or(|(device, b)| d.device == device && d.button == b);
        let Some(d) = self.dock.take_if(mine) else { return };
        let Way::Sideways { progress, speed } = d.way else { return };
        // A hand that rests before it lets go has no speed.
        let rested = self.now.saturating_sub(d.last) > 80 * MS;
        let speed = if rested || cancel { 0.0 } else { speed };
        let phase = if cancel { Phase::Cancelled } else { Phase::Ended };
        self.effects.push(Effect::Dock(DockSwipe { phase, progress, speed }));
    }
}
