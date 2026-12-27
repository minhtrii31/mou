//! What the live inspector shows. Nothing here is stored or logged.

use super::{Effect, Engine, Event, KeyState, Kind, Phase, Verdict};
use crate::action::Touch;
use crate::text::t;
use crate::tf;
use crate::types::{DeviceId, Ns};

#[derive(Clone, Debug, PartialEq)]
pub struct Trace {
    pub t: Ns,
    pub device: Option<DeviceId>,
    pub input: String,
    /// Indexes of the rules that applied.
    pub rules: Vec<usize>,
    pub output: String,
}

const MAX_TRACES: usize = 200;

impl Engine {
    pub(super) fn trace(&mut self, ev: &Event, verdict: Verdict, first_effect: usize) {
        let input = match ev.kind {
            Kind::Down { button, clicks: 0 | 1 } => tf!("{} down", button),
            Kind::Down { button, clicks } => tf!("{} down (click {})", button, clicks),
            Kind::Up { button } => tf!("{} up", button),
            Kind::Wheel(w) => {
                let axis = |name: &str, d: super::AxisDelta| {
                    if d == super::AxisDelta::default() {
                        String::new()
                    } else {
                        tf!(
                            "{} {} notches, {} lines, {} px;",
                            name,
                            format!("{:+}", d.notches),
                            format!("{:+}", d.lines),
                            format!("{:+}", d.points)
                        )
                    }
                };
                let kind = if w.gesture { t("trace|scroll gesture") } else { t("trace|wheel") };
                let text = format!(
                    "{kind} {} {}",
                    axis(t("trace|vertical"), w.vertical),
                    axis(t("trace|horizontal"), w.horizontal)
                );
                text.trim_end().trim_end_matches(';').to_string()
            }
            // Movement arrives far too often to list.
            Kind::Move { .. } | Kind::Mods => return,
        };
        let mods = if ev.mods.is_empty() { String::new() } else { format!("{} + ", ev.mods) };
        let mut out: Vec<String> = self.effects[first_effect..].iter().map(describe).collect();
        match verdict {
            Verdict::Pass => out.push(t("unchanged").into()),
            Verdict::Button(b) => out.push(tf!("becomes {}", b)),
            Verdict::Scroll(s) => out.push(tf!("scrolls {}", scroll(&s))),
            Verdict::Drag(b) => out.push(tf!("drag with {}", b)),
            Verdict::Move => out.push(t("pointer only").into()),
            Verdict::Drop if out.is_empty() => {
                let gliding = self.wheels.get(&ev.device).is_some_and(super::WheelState::is_moving);
                out.push(match ev.kind {
                    Kind::Wheel(_) if gliding => t("follows the smooth curve").into(),
                    Kind::Down { .. } if !self.candidates.is_empty() => {
                        t("waiting: may become a gesture").into()
                    }
                    _ => t("handled by mou").into(),
                });
            }
            Verdict::Drop => {}
        }
        let rules = self.settings(ev.device).rules.clone();
        if self.traces.len() >= MAX_TRACES {
            self.traces.remove(0);
        }
        self.traces.push(Trace {
            t: ev.t,
            device: ev.device,
            input: format!("{mods}{input}"),
            rules,
            output: out.join(", "),
        });
    }
}

fn scroll(s: &super::ScrollOut) -> String {
    let unit = |a: &super::AxisOut| {
        if s.continuous {
            tf!("{} px", format!("{:+}", a.points))
        } else {
            tf!("{} lines", format!("{:+.1}", a.exact))
        }
    };
    match (s.vertical.exact != 0.0, s.horizontal.exact != 0.0) {
        (true, true) => tf!("{} vertical, {} horizontal", unit(&s.vertical), unit(&s.horizontal)),
        (_, true) => tf!("{} horizontal", unit(&s.horizontal)),
        _ => tf!("{} vertical", unit(&s.vertical)),
    }
}

fn describe(e: &Effect) -> String {
    match e {
        Effect::Button { button, down, .. } => {
            if *down {
                tf!("{} press", button)
            } else {
                tf!("{} release", button)
            }
        }
        Effect::Scroll(s) => tf!("scrolls {}", scroll(s)),
        Effect::Keys { combo, state } => match state {
            KeyState::Down => tf!("key {} press", combo),
            KeyState::Repeat => tf!("key {} repeat", combo),
            KeyState::Up => tf!("key {} release", combo),
        },
        Effect::Run(a) => tf!("action: {}", a.title()),
        Effect::Navigate { forward } => {
            if *forward { t("trace|swipe forward") } else { t("trace|swipe back") }.into()
        }
        Effect::Touch { kind, phase, amount } => {
            let name = if *kind == Touch::Pinch { t("pinch") } else { t("rotate") };
            if *phase == Phase::Changed { format!("{name} {amount:+.2}") } else { name.into() }
        }
        Effect::Dock(_) => t("trace|swipe with three fingers").into(),
        Effect::Apps(_) => t("trace|app switcher").into(),
        Effect::SlowPointer { on, .. } => {
            if *on { t("trace|slow pointer") } else { t("trace|normal pointer") }.into()
        }
        Effect::Warp(_) => t("pointer held in place").into(),
        Effect::AutoScrollMark(p) => {
            if p.is_some() { t("trace|auto scroll on") } else { t("trace|auto scroll off") }.into()
        }
        Effect::AskPressable { .. } => t("looking for a link under the pointer").into(),
        Effect::WheelDetected { kind, .. } => tf!("detected: {}", t(kind.title())),
    }
}
