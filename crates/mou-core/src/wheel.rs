//! Finds out what kind of wheel a mouse has by watching it, and suggests settings.

use crate::config::{AxisLayer, Smoothing};
use crate::types::{MS, Ns};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WheelKind {
    Notched,
    FreeSpinning,
    HighResolution,
}

impl WheelKind {
    pub const fn title(self) -> &'static str {
        match self {
            Self::Notched => "Notched wheel",
            Self::FreeSpinning => "Free-spinning wheel",
            Self::HighResolution => "High-resolution wheel",
        }
    }

    pub const fn reason(self) -> &'static str {
        match self {
            Self::Notched => "It moves in whole steps with irregular pauses between them.",
            Self::FreeSpinning => "It keeps turning by itself and slows down evenly.",
            Self::HighResolution => "It reports fractions of a step.",
        }
    }

    /// Settings that suit this wheel, and why.
    pub fn suggestion(self) -> (AxisLayer, &'static str) {
        let layer = |smooth| AxisLayer { smooth: Some(smooth), ..Default::default() };
        match self {
            Self::Notched => (
                layer(Smoothing::EaseInOut),
                "A smooth curve hides the steps and follows the speed of your hand.",
            ),
            Self::FreeSpinning => (
                layer(Smoothing::EaseOutQuartic),
                "The wheel already has its own momentum, so a short run-out keeps it under control.",
            ),
            Self::HighResolution => {
                (layer(Smoothing::Linear), "The wheel is already smooth, so mou should add almost no delay.")
            }
        }
    }
}

/// A gap longer than this ends a run.
const RUN_GAP: Ns = 160 * MS;
const MAX_EVENTS: usize = 400;
const MIN_EVENTS: usize = 40;

/// Statistics of one wheel.
#[derive(Clone, Debug, Default)]
pub struct WheelObserver {
    events: VecDeque<(Ns, f64)>,
    since_check: usize,
    kind: Option<WheelKind>,
}

impl WheelObserver {
    /// Takes one wheel event, measured in notches. Returns the kind when it becomes known or changes.
    pub fn observe(&mut self, t: Ns, notches: f64) -> Option<WheelKind> {
        if notches == 0.0 {
            return None;
        }
        if self.events.len() == MAX_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back((t, notches));
        self.since_check += 1;
        // The check reads all events, so do it rarely.
        if self.since_check < 20 || self.events.len() < MIN_EVENTS {
            return None;
        }
        self.since_check = 0;
        let kind = self.classify()?;
        if self.kind == Some(kind) {
            return None;
        }
        // Free spinning is optional on many mice. Having seen it once stays true.
        if self.kind == Some(WheelKind::FreeSpinning) && kind == WheelKind::Notched {
            return None;
        }
        self.kind = Some(kind);
        Some(kind)
    }

    pub fn kind(&self) -> Option<WheelKind> {
        self.kind
    }

    /// How far the evidence is, from 0 to 1.
    pub fn progress(&self) -> f64 {
        (self.events.len() as f64 / MIN_EVENTS as f64).min(1.0)
    }

    fn classify(&self) -> Option<WheelKind> {
        let fractions = self.events.iter().filter(|(_, d)| (d - d.round()).abs() > 0.01).count();
        if fractions * 5 >= self.events.len() {
            return Some(WheelKind::HighResolution);
        }
        let mut runs = 0;
        let mut run: Vec<f64> = Vec::new();
        let mut spinning = false;
        let mut last: Option<(Ns, f64)> = None;
        for &(t, d) in &self.events {
            match last {
                Some((t0, s)) if t.saturating_sub(t0) < RUN_GAP && s == d.signum() => {
                    run.push(t.saturating_sub(t0).max(MS) as f64 / d.abs());
                }
                _ => {
                    spinning |= is_flywheel(&run);
                    run.clear();
                    runs += 1;
                }
            }
            last = Some((t, d.signum()));
        }
        spinning |= is_flywheel(&run);
        if spinning {
            Some(WheelKind::FreeSpinning)
        } else if runs >= 5 {
            Some(WheelKind::Notched)
        } else {
            None
        }
    }
}

/// `run` holds the time per notch. A flywheel slows down evenly; a finger is irregular.
fn is_flywheel(run: &[f64]) -> bool {
    if run.len() < 24 {
        return false;
    }
    // Look at the run-out only: the start is still pushed by the finger.
    let tail = &run[run.len() / 3..];
    let smooth: Vec<f64> = tail.windows(4).map(|w| w.iter().sum::<f64>() / 4.0).collect();
    let jitter = tail.windows(2).map(|w| (w[1] / w[0]).ln().abs()).sum::<f64>() / (tail.len() - 1) as f64;
    let slowing =
        smooth.windows(2).filter(|w| w[1] >= w[0] * 0.98).count() as f64 / (smooth.len() - 1) as f64;
    let ratio = smooth[smooth.len() - 1] / smooth[0];
    jitter < 0.3 && slowing > 0.8 && ratio > 1.5
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small deterministic random number generator.
    fn noise(seed: &mut u64) -> f64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*seed >> 33) as f64 / (1u64 << 31) as f64
    }

    #[test]
    fn a_finger_on_notches() {
        let mut o = WheelObserver::default();
        let (mut t, mut seed) = (0, 7);
        for flick in 0..40 {
            for _ in 0..5 {
                t += 18 * MS + (noise(&mut seed) * 45.0) as Ns * MS;
                o.observe(t, if flick % 7 == 6 { -1.0 } else { 1.0 });
            }
            t += 250 * MS;
        }
        assert_eq!(o.kind(), Some(WheelKind::Notched));
    }

    #[test]
    fn a_flywheel() {
        let mut o = WheelObserver::default();
        let (mut t, mut seed) = (0, 3);
        for _ in 0..4 {
            let mut gap = 9.0;
            for _ in 0..60 {
                t += (gap * (0.95 + 0.1 * noise(&mut seed)) * 1e6) as Ns;
                gap *= 1.04;
                o.observe(t, 1.0);
            }
            t += 700 * MS;
        }
        assert_eq!(o.kind(), Some(WheelKind::FreeSpinning));
    }

    #[test]
    fn fractions_mean_high_resolution() {
        let mut o = WheelObserver::default();
        let mut found = None;
        for i in 0..60 {
            found = found.or(o.observe(i * 8 * MS, 0.125));
        }
        assert_eq!(found, Some(WheelKind::HighResolution));
    }

    #[test]
    fn too_little_evidence_says_nothing() {
        let mut o = WheelObserver::default();
        for i in 0..30 {
            assert_eq!(o.observe(i * 300 * MS, 1.0), None);
        }
        assert!(o.progress() < 1.0);
    }
}
