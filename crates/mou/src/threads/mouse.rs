//! HID values arrive independently of the event tap. Keep times only, with no waiting in either callback.
use mou_core::types::{Button, DeviceId, DeviceInfo};
use mou_sys::hid::MouseInput;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
struct Activity {
    last: AtomicU64,
    transitions: [[AtomicU64; 32]; 2],
}

#[derive(Default)]
pub struct Inputs(Vec<(DeviceId, Arc<Activity>)>);

impl Activity {
    fn note(&self, button: Option<(Button, bool)>, t: u64) {
        if let Some((b, down)) = button
            && let Some(slot) = self.transitions[usize::from(down)].get(b.0 as usize)
        {
            slot.store(t, Ordering::Relaxed);
        }
        self.last.store(t, Ordering::Relaxed);
    }
}

impl Inputs {
    /// Run on the main thread. The tap only gets the shared timestamps. `motion` is for [`Self::recent`].
    pub fn watch(&mut self, id: DeviceId, info: &DeviceInfo, motion: bool) -> Option<MouseInput> {
        let activity = Arc::<Activity>::default();
        let handle = activity.clone();
        let input = MouseInput::watch(info, motion, move |button, t| handle.note(button, t))?;
        self.0.push((id, activity));
        Some(input)
    }

    /// Even a very recent movement is insufficient for left or right. The same
    /// button transition must match the time stamped on the CGEvent.
    pub fn sender(&self, button: Button, down: bool, t: u64) -> Option<DeviceId> {
        if t == 0 || !button.is_standard() {
            return None;
        }
        let mut matching = self.0.iter().filter(|(_, a)| {
            a.transitions[usize::from(down)][button.0 as usize].load(Ordering::Relaxed) == t
        });
        let &(id, _) = matching.next()?;
        matching.next().is_none().then_some(id)
    }

    pub fn recent(&self, after: u64, t: u64) -> Option<DeviceId> {
        let mut newest = after;
        let mut sender = None;
        for (id, a) in &self.0 {
            let time = a.last.load(Ordering::Relaxed);
            if time > t || time < newest {
                continue;
            }
            sender = (time > newest).then_some(*id);
            newest = time;
        }
        sender
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_matching_physical_press_can_identify_an_unnamed_primary_click() {
        let a = Arc::<Activity>::default();
        let b = Arc::<Activity>::default();
        let inputs = Inputs(vec![(DeviceId(1), a.clone()), (DeviceId(2), b.clone())]);
        a.note(None, 99);
        assert_eq!(inputs.sender(Button::LEFT, true, 100), None);
        a.note(Some((Button::RIGHT, true)), 100);
        assert_eq!(inputs.sender(Button::LEFT, true, 100), None);
        assert_eq!(inputs.sender(Button::RIGHT, true, 101), None);
        assert_eq!(inputs.sender(Button::RIGHT, true, 100), Some(DeviceId(1)));
        b.note(Some((Button::RIGHT, true)), 100);
        assert_eq!(inputs.sender(Button::RIGHT, true, 100), None);
        a.note(Some((Button::LEFT, false)), 101);
        assert_eq!(inputs.sender(Button::LEFT, true, 101), None);
    }

    #[test]
    fn use_only_mouse_activity_before_the_event_and_after_the_last_known_sender() {
        let a = Arc::<Activity>::default();
        let b = Arc::<Activity>::default();
        let inputs = Inputs(vec![(DeviceId(1), a.clone()), (DeviceId(2), b.clone())]);
        a.note(None, 90);
        b.note(None, 101);
        assert_eq!(inputs.recent(0, 100), Some(DeviceId(1)));
        assert_eq!(inputs.recent(91, 100), None);
        assert_eq!(inputs.recent(91, 102), Some(DeviceId(2)));
        a.note(None, 101);
        assert_eq!(inputs.recent(91, 102), None);
    }

    #[test]
    fn missing_sender_distinguishes_two_mice_releasing_the_same_button() {
        let a = Arc::<Activity>::default();
        let b = Arc::<Activity>::default();
        let inputs = Inputs(vec![(DeviceId(1), a.clone()), (DeviceId(2), b.clone())]);
        a.note(Some((Button::MIDDLE, true)), 10);
        b.note(Some((Button::MIDDLE, true)), 11);
        a.note(Some((Button::MIDDLE, false)), 12);
        b.note(None, 13);
        assert_eq!(inputs.sender(Button::MIDDLE, false, 12), Some(DeviceId(1)));
    }
}
