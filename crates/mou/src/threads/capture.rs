//! Recording a trigger by using the mouse.

use mou_core::engine::Kind;
use mou_core::trigger::{Input, Trigger};
use mou_core::types::{Button, Dir, Mods};

/// Swallows input until it has seen a complete trigger, and then until all its buttons are released.
#[derive(Default)]
pub struct Capture {
    mods: Mods,
    down: Vec<Button>,
    seen: Vec<Button>,
    done: bool,
}

pub struct Answer {
    pub pass: bool,
    pub trigger: Option<Trigger>,
}

impl Capture {
    /// Stops recording. Buttons that are down still have to be swallowed.
    pub fn cancel(&mut self) {
        self.done = true;
    }

    /// The mouse is gone or the Mac goes to sleep, so the releases may never come. Waiting for them would swallow a later
    /// one whose press has passed.
    pub fn lose_buttons(&mut self) {
        self.down.clear();
        self.seen.clear();
    }

    pub fn is_over(&self) -> bool {
        self.done && self.down.is_empty()
    }

    /// A plain left press can start a chord, but it must also reach the Cancel button.
    /// Use the same decision for its release, even if other buttons or modifiers changed.
    fn button_answer(&self, button: Button) -> Answer {
        let pass = button == Button::LEFT && self.mods.is_empty() && self.seen.first() == Some(&Button::LEFT);
        Answer { pass, trigger: None }
    }

    pub fn handle(&mut self, kind: &Kind, mods: Mods) -> Answer {
        let pass = Answer { pass: true, trigger: None };
        match kind {
            Kind::Down { button, .. } => {
                if self.done {
                    // Its release was lost. This press passes, so the next release has to pass as well.
                    self.down.retain(|b| b != button);
                    return pass;
                }
                if self.down.is_empty() {
                    self.mods = mods;
                }
                self.down.push(*button);
                if !self.seen.contains(button) {
                    self.seen.push(*button);
                }
                self.button_answer(*button)
            }
            Kind::Up { button } => {
                let Some(i) = self.down.iter().position(|b| b == button) else { return pass };
                self.down.remove(i);
                let mut answer = self.button_answer(*button);
                if self.done || !self.down.is_empty() {
                    return answer;
                }
                if answer.pass && self.seen == [Button::LEFT] {
                    self.seen.clear();
                    return answer;
                }
                self.done = true;
                let mut buttons = std::mem::take(&mut self.seen);
                buttons.sort();
                let t = Trigger { mods: self.mods, hold: vec![], input: Input::Buttons(buttons) };
                answer.trigger = t.check().is_ok().then_some(t);
                answer
            }
            Kind::Wheel(w) if !self.done && !w.gesture => {
                let Some(dir) = w.mapping_direction() else { return pass };
                // Plain scrolling is probably not meant.
                let plain = self.down.is_empty() && mods.is_empty();
                if plain && matches!(dir, Dir::Up | Dir::Down) {
                    return pass;
                }
                self.done = true;
                let mut hold = self.down.clone();
                hold.sort();
                hold.dedup();
                Answer { pass: false, trigger: Some(Trigger { mods, hold, input: Input::Wheel(dir) }) }
            }
            _ => pass,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mou_core::engine::{AxisDelta, WheelInput};

    const fn down(b: Button) -> Kind {
        Kind::Down { button: b, clicks: 1 }
    }
    const fn up(b: Button) -> Kind {
        Kind::Up { button: b }
    }
    fn wheel(lines: f64) -> Kind {
        Kind::Wheel(WheelInput { vertical: AxisDelta { lines, ..Default::default() }, ..Default::default() })
    }

    fn record(events: &[(Kind, Mods)]) -> (Option<String>, Vec<bool>) {
        let mut c = Capture::default();
        let mut t = None;
        let mut passed = vec![];
        for (k, m) in events {
            let a = c.handle(k, *m);
            t = t.or(a.trigger);
            passed.push(a.pass);
        }
        assert!(c.is_over() || t.is_none());
        (t.map(|t| t.to_string()), passed)
    }

    #[test]
    fn records_buttons_combinations_and_the_wheel() {
        let n = Mods::NONE;
        let (t, p) = record(&[(down(Button::BACK), Mods::CMD), (up(Button::BACK), n)]);
        assert_eq!((t.as_deref(), p), (Some("cmd+back"), vec![false, false]));
        let (t, _) = record(&[
            (down(Button::RIGHT), n),
            (down(Button::LEFT), n),
            (up(Button::RIGHT), n),
            (up(Button::LEFT), n),
        ]);
        assert_eq!(t.as_deref(), Some("left+right"));
        let (t, p) =
            record(&[(down(Button::BACK), n), (wheel(1.0), n), (wheel(1.0), n), (up(Button::BACK), n)]);
        assert_eq!((t.as_deref(), p), (Some("hold back > wheel-up"), vec![false, false, true, false]));
    }

    #[test]
    fn plain_clicks_and_scrolling_keep_working() {
        let n = Mods::NONE;
        let (t, p) = record(&[(down(Button::LEFT), n), (up(Button::LEFT), n), (wheel(-1.0), n)]);
        assert_eq!((t, p), (None, vec![true; 3]));
    }

    #[test]
    fn left_first_records_a_chord_and_passes_both_halves_of_the_left_click() {
        let n = Mods::NONE;
        for (first, last) in [(Button::RIGHT, Button::LEFT), (Button::LEFT, Button::RIGHT)] {
            let (t, p) =
                record(&[(down(Button::LEFT), n), (down(Button::RIGHT), n), (up(first), n), (up(last), n)]);
            assert_eq!(t.as_deref(), Some("left+right"));
            assert_eq!(p, [true, false, first == Button::LEFT, last == Button::LEFT]);
        }
    }

    #[test]
    fn holding_left_records_the_wheel_without_stealing_the_release() {
        let n = Mods::NONE;
        let (t, p) = record(&[(down(Button::LEFT), n), (wheel(1.0), n), (up(Button::LEFT), n)]);
        assert_eq!((t.as_deref(), p), (Some("hold left > wheel-up"), vec![true, false, true]));
    }

    #[test]
    fn a_plain_left_click_does_not_join_the_next_trigger() {
        let n = Mods::NONE;
        let (t, p) = record(&[
            (down(Button::LEFT), n),
            (up(Button::LEFT), n),
            (down(Button::LEFT), Mods::CMD),
            (up(Button::LEFT), n),
        ]);
        assert_eq!((t.as_deref(), p), (Some("cmd+left"), vec![true, true, false, false]));
    }

    #[test]
    fn a_lost_release_never_costs_a_later_one() {
        let (n, back) = (Mods::NONE, Button::BACK);
        let mut c = Capture::default();
        assert!(!c.handle(&down(back), n).pass);
        c.cancel();
        assert!(!c.is_over());
        assert!(c.handle(&down(back), n).pass);
        assert!(c.is_over() && c.handle(&up(back), n).pass);

        // The mouse was unplugged while its button was down.
        let mut c = Capture::default();
        assert!(!c.handle(&down(back), n).pass);
        c.lose_buttons();
        assert!(c.handle(&up(back), n).pass);
        assert!(!c.is_over(), "recording goes on");
        assert!(!c.handle(&down(Button::MIDDLE), n).pass);
        assert_eq!(c.handle(&up(Button::MIDDLE), n).trigger.unwrap().to_string(), "middle");
        let mut c = Capture::default();
        c.handle(&down(back), n);
        c.cancel();
        c.lose_buttons();
        assert!(c.is_over());
    }

    #[test]
    fn overlapping_plain_left_clicks_keep_both_releases() {
        let n = Mods::NONE;
        let (t, p) = record(&[
            (down(Button::LEFT), n),
            (down(Button::LEFT), n),
            (up(Button::LEFT), n),
            (up(Button::LEFT), n),
            (down(Button::MIDDLE), n),
            (up(Button::MIDDLE), n),
        ]);
        assert_eq!((t.as_deref(), p), (Some("middle"), vec![true, true, true, true, false, false]));
    }

    #[test]
    fn recording_follows_the_finger_with_natural_scrolling() {
        let n = Mods::NONE;
        let axis = AxisDelta { lines: -1.0, ..Default::default() };
        for (vertical, horizontal, expected) in [
            (axis, AxisDelta::default(), "hold back > wheel-up"),
            (AxisDelta::default(), axis, "hold back > wheel-left"),
        ] {
            let w = Kind::Wheel(WheelInput { vertical, horizontal, flipped: true, ..Default::default() });
            let (t, p) = record(&[(down(Button::BACK), n), (w, n), (up(Button::BACK), n)]);
            assert_eq!((t.as_deref(), p), (Some(expected), vec![false; 3]));
        }
    }
}
