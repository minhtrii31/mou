//! Posting events: clicks, scrolling, keys, and trackpad-style gestures.

use crate::cf;
use crate::event::{TAG, cg_point, field, flags_from, write_scroll};
use crate::ffi::Ref;
use crate::guard::guard;
use crate::keymap::KeyMap;
use crate::private::private_fn;
use mou_core::action::Touch;
use mou_core::engine::{Apps, DockSwipe, KeyState, Phase, ScrollOut};
use mou_core::keys::Combo;
use mou_core::types::{Button, Mods, Point};
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGAssociateMouseAndMouseCursorPosition, CGEvent, CGEventField, CGEventFilterMask, CGEventFlags,
    CGEventSource, CGEventSourceStateID, CGEventSuppressionState, CGEventTapLocation, CGEventType,
    CGMouseButton, CGScrollEventUnit, CGWarpMouseCursorPosition,
};
use objc2_foundation::NSPoint;

/// Below mou's own taps, so mou never sees its own events again.
const PLACE: CGEventTapLocation = CGEventTapLocation::SessionEventTap;

private_fn!(fn hid_event = c"IOHIDEventCreate" (Ref, u32, u64, u32) -> Ref);
private_fn!(fn set_hid_phase = c"IOHIDEventSetPhase" (Ref, u16));
private_fn!(fn set_hid_integer = c"IOHIDEventSetIntegerValue" (Ref, u32, isize));
private_fn!(fn set_hid_float = c"IOHIDEventSetFloatValue" (Ref, u32, f64));
private_fn!(fn append_hid_event = c"IOHIDEventAppendEvent" (Ref, Ref, u32));
private_fn!(fn attach_hid_event = c"SLEventSetIOHIDEvent" (Ref, Ref));

/// Creates and posts events. Each thread has its own.
pub struct Poster {
    source: Option<CFRetained<CGEventSource>>,
    keys: KeyMap,
    /// Command is held for the app switcher.
    switching: bool,
}

/// The event inside of an event that the Dock looks at. Fields are numbered from the type.
mod dock {
    pub const EVENT: u32 = 30;
    pub const SWIPE: u32 = 23;
    pub const MOTION: u32 = SWIPE << 16 | 1;
    pub const PROGRESS: u32 = SWIPE << 16 | 2;
    pub const FLAVOR: u32 = SWIPE << 16 | 5;
    /// Swipes that start on the trackpad and belong to spaces.
    pub const FLAVOR_SPACES: isize = 3;
    pub const SIDEWAYS: isize = 1;
    pub const VELOCITY: u32 = 9;
}

mod gesture {
    use super::CGEventField as F;
    pub const TYPE: u32 = 29;
    pub const HID_TYPE: F = F(110);
    pub const ZOOM: F = F(113);
    pub const ROTATION: F = F(114);
    pub const HID_ROTATION: i64 = 5;
    pub const SWIPE: F = F(115);
    pub const SERIES: F = F(117);
    pub const SCROLL_X: F = F(118);
    pub const SCROLL_Y: F = F(119);
    pub const PHASE: F = F(132);
    pub const SCROLL_BITS: F = F(135);
    pub const HID_SCROLL: i64 = 6;
    pub const HID_ZOOM: i64 = 8;
    pub const HID_SWIPE: i64 = 16;
    pub const HID_ZOOM_TOGGLE: i64 = 22;
    pub const HID_STARTED: i64 = 61;
    pub const HID_ENDED: i64 = 62;
}

const fn phase_number(p: Phase) -> i64 {
    match p {
        Phase::Began => 1,
        Phase::Changed => 2,
        Phase::Ended => 4,
        Phase::Cancelled => 8,
    }
}

impl Default for Poster {
    fn default() -> Self {
        Self::new()
    }
}

impl Poster {
    pub fn new() -> Self {
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState);
        // macOS can hold back the real mouse, trackpad and keyboard after a posted event. mou never wants that.
        for state in [
            CGEventSuppressionState::EventSuppressionStateSuppressionInterval,
            CGEventSuppressionState::EventSuppressionStateRemoteMouseDrag,
        ] {
            CGEventSource::set_local_events_filter_during_suppression_state(
                source.as_deref(),
                CGEventFilterMask::all(),
                state,
            );
        }
        CGEventSource::set_local_events_suppression_interval(source.as_deref(), 0.0);
        Self { source, keys: KeyMap::default(), switching: false }
    }

    pub fn set_keymap(&mut self, keys: KeyMap) {
        self.keys = keys;
    }

    fn post(&self, e: &CGEvent) {
        CGEvent::set_integer_value_field(Some(e), field::USER_DATA, TAG);
        CGEvent::post(PLACE, Some(e));
    }

    pub fn button(&self, b: Button, down: bool, pos: Point, clicks: u8, mods: Mods) {
        use CGEventType as T;
        let (kind, cg) = match (b, down) {
            (Button::LEFT, true) => (T::LeftMouseDown, CGMouseButton::Left),
            (Button::LEFT, false) => (T::LeftMouseUp, CGMouseButton::Left),
            (Button::RIGHT, true) => (T::RightMouseDown, CGMouseButton::Right),
            (Button::RIGHT, false) => (T::RightMouseUp, CGMouseButton::Right),
            (_, true) => (T::OtherMouseDown, CGMouseButton::Center),
            (_, false) => (T::OtherMouseUp, CGMouseButton::Center),
        };
        // A release belongs where the pointer is now.
        let pos = if down { pos } else { pointer().unwrap_or(pos) };
        let Some(e) = CGEvent::new_mouse_event(self.source.as_deref(), kind, cg_point(pos), cg) else {
            return;
        };
        CGEvent::set_integer_value_field(Some(&e), field::BUTTON, b.0.into());
        CGEvent::set_integer_value_field(Some(&e), field::CLICKS, clicks.into());
        CGEvent::set_flags(Some(&e), flags_from(mods));
        self.post(&e);
    }

    pub fn scroll(&self, s: &ScrollOut) {
        let unit = if s.continuous { CGScrollEventUnit::Pixel } else { CGScrollEventUnit::Line };
        let Some(e) = CGEvent::new_scroll_wheel_event2(self.source.as_deref(), unit, 2, 0, 0, 0) else {
            return;
        };
        write_scroll(&e, s);
        CGEvent::set_flags(Some(&e), flags_from(s.mods));
        let Some(phase) = s.phase else { return self.post(&e) };
        if s.momentum {
            let number = match phase {
                Phase::Began => 1,
                Phase::Changed => 2,
                Phase::Ended | Phase::Cancelled => 3,
            };
            CGEvent::set_integer_value_field(Some(&e), field::MOMENTUM_PHASE, number);
            return self.post(&e);
        }
        // Apps bounce at the end of a page only if the gesture around the scrolling is complete.
        CGEvent::set_integer_value_field(Some(&e), field::SCROLL_PHASE, phase_number(phase));
        if phase == Phase::Began {
            self.scroll_series(true);
        }
        if let Some(g) = self.gesture(gesture::HID_SCROLL) {
            let set = |f, v| CGEvent::set_double_value_field(Some(&g), f, v);
            CGEvent::set_integer_value_field(Some(&g), gesture::PHASE, phase_number(phase));
            CGEvent::set_integer_value_field(Some(&g), gesture::SCROLL_BITS, 1);
            set(gesture::SCROLL_X, s.horizontal.points as f64);
            set(gesture::SCROLL_Y, s.vertical.points as f64);
            self.post(&g);
        }
        self.post(&e);
        if matches!(phase, Phase::Ended | Phase::Cancelled) {
            self.scroll_series(false);
        }
    }

    fn gesture(&self, hid_type: i64) -> Option<CFRetained<CGEvent>> {
        let e = CGEvent::new(self.source.as_deref())?;
        CGEvent::set_type(Some(&e), CGEventType(gesture::TYPE));
        CGEvent::set_flags(Some(&e), CGEventFlags(0));
        CGEvent::set_integer_value_field(Some(&e), gesture::HID_TYPE, hid_type);
        Some(e)
    }

    fn scroll_series(&self, started: bool) {
        if let Some(e) = self.gesture(if started { gesture::HID_STARTED } else { gesture::HID_ENDED }) {
            CGEvent::set_integer_value_field(Some(&e), gesture::SERIES, gesture::HID_SCROLL);
            self.post(&e);
        }
    }

    /// The two-finger swipe that goes back or forward.
    pub fn navigate(&self, forward: bool) {
        for (phase, value) in [(Phase::Began, if forward { 8 } else { 4 }), (Phase::Ended, 0)] {
            if let Some(e) = self.gesture(gesture::HID_SWIPE) {
                CGEvent::set_integer_value_field(Some(&e), gesture::PHASE, phase_number(phase));
                CGEvent::set_integer_value_field(Some(&e), gesture::SWIPE, value);
                self.post(&e);
            }
        }
    }

    /// Two fingers that move apart or turn.
    pub fn touch(&self, kind: Touch, phase: Phase, amount: f64) {
        let (hid, field) = match kind {
            Touch::Pinch => (gesture::HID_ZOOM, gesture::ZOOM),
            Touch::Rotate => (gesture::HID_ROTATION, gesture::ROTATION),
        };
        if let Some(e) = self.touch_event(hid, field, phase, amount) {
            self.post(&e);
        }
    }

    fn touch_event(
        &self,
        hid: i64,
        field: CGEventField,
        phase: Phase,
        amount: f64,
    ) -> Option<CFRetained<CGEvent>> {
        let e = self.gesture(hid)?;
        CGEvent::set_integer_value_field(Some(&e), gesture::PHASE, phase_number(phase));
        CGEvent::set_double_value_field(Some(&e), field, amount);
        Some(e)
    }

    /// One moment of a swipe with three fingers. The spaces follow the hand: macOS turns the direction around
    /// if `natural` scrolling is off, so this turns it back. Returns false if this macOS does not offer it.
    pub fn dock(&self, s: &DockSwipe, natural: bool) -> bool {
        let sign = if natural { 1.0 } else { -1.0 };
        let (Some(create), Some(set_phase), Some(set_integer), Some(set_float), Some(append), Some(attach)) = (
            hid_event(),
            set_hid_phase(),
            set_hid_integer(),
            set_hid_float(),
            append_hid_event(),
            attach_hid_event(),
        ) else {
            return false;
        };
        let Some(e) = CGEvent::new(self.source.as_deref()) else { return false };
        CGEvent::set_type(Some(&e), CGEventType(dock::EVENT));
        // SAFETY: null is the default allocator, both types exist, and "Create" returns an owned object.
        // Every object lives until the end of the block, and the functions that connect them retain them.
        // All fields belong to the type of the event they are set on.
        unsafe {
            let Some(swipe) = cf::owned(create(std::ptr::null(), dock::SWIPE, 0, 0)) else { return false };
            let hid = cf::ptr(&*swipe);
            set_phase(hid, phase_number(s.phase) as u16);
            set_integer(hid, dock::MOTION, dock::SIDEWAYS);
            set_integer(hid, dock::FLAVOR, dock::FLAVOR_SPACES);
            set_float(hid, dock::PROGRESS, s.progress * sign);
            if matches!(s.phase, Phase::Ended | Phase::Cancelled)
                && let Some(velocity) = cf::owned(create(std::ptr::null(), dock::VELOCITY, 0, 0))
            {
                let v = cf::ptr(&*velocity);
                set_float(v, dock::VELOCITY << 16, s.speed * sign);
                set_float(v, dock::VELOCITY << 16 | 1, s.speed * sign);
                append(hid, v, 0);
            }
            attach(cf::ptr(&*e), hid);
        }
        self.post(&e);
        true
    }

    /// Command stays down while the user steps through the apps.
    pub fn apps(&mut self, step: Apps) {
        const COMMAND: u16 = 0x37;
        const SHIFT: u16 = 0x38;
        const TAB: u16 = 0x30;
        if step == Apps::Done {
            if std::mem::take(&mut self.switching) {
                self.key(COMMAND, false, Mods::NONE, true, false);
            }
            return;
        }
        if !std::mem::replace(&mut self.switching, true) {
            self.key(COMMAND, true, Mods::CMD, true, false);
        }
        let back = step == Apps::Previous;
        let mods = if back { Mods::CMD.with(Mods::SHIFT) } else { Mods::CMD };
        if back {
            self.key(SHIFT, true, mods, true, false);
        }
        self.key(TAB, true, mods, false, false);
        self.key(TAB, false, mods, false, false);
        if back {
            self.key(SHIFT, false, Mods::CMD, true, false);
        }
    }

    /// The double tap with two fingers.
    pub fn smart_zoom(&self) {
        if let Some(e) = self.gesture(gesture::HID_ZOOM_TOGGLE) {
            self.post(&e);
        }
    }

    pub fn keys(&self, combo: &Combo, state: KeyState) {
        let codes = self.keys.codes(combo);
        match state {
            KeyState::Down => {
                let mut mods = Mods::NONE;
                for (code, m) in codes {
                    mods = m.map_or(mods, |m| mods.with(m));
                    self.key(code, true, mods, m.is_some(), false);
                }
            }
            KeyState::Repeat => {
                for (code, _) in codes.into_iter().filter(|(_, m)| m.is_none()) {
                    self.key(code, true, combo.mods(), false, true);
                }
            }
            KeyState::Up => {
                let mut mods = combo.mods();
                for (code, m) in codes.into_iter().rev() {
                    mods = m.map_or(mods, |m| mods.without(m));
                    self.key(code, false, mods, m.is_some(), false);
                }
            }
        }
    }

    /// Posts one key with exactly these modifiers.
    pub(crate) fn key(&self, code: u16, down: bool, mods: Mods, is_modifier: bool, repeat: bool) {
        const AUTO_REPEAT: CGEventField = CGEventField(8);
        let Some(e) = CGEvent::new_keyboard_event(self.source.as_deref(), code, down) else { return };
        if is_modifier {
            CGEvent::set_type(Some(&e), CGEventType::FlagsChanged);
        }
        // Arrow and function keys carry flags of their own. Real keys are never coalesced.
        let own =
            CGEvent::flags(Some(&e)).0 & (CGEventFlags::MaskSecondaryFn.0 | CGEventFlags::MaskNumericPad.0);
        CGEvent::set_flags(Some(&e), CGEventFlags(own | CGEventFlags::MaskNonCoalesced.0) | flags_from(mods));
        if repeat {
            CGEvent::set_integer_value_field(Some(&e), AUTO_REPEAT, 1);
        }
        self.post(&e);
    }

    /// Presses a key together with the globe key.
    pub(crate) fn globe(&self, code: u16) {
        const GLOBE: u16 = 0x3f;
        let fn_flag = CGEventFlags(CGEventFlags::MaskSecondaryFn.0 | CGEventFlags::MaskNonCoalesced.0);
        for (c, down) in [(GLOBE, true), (code, true), (code, false), (GLOBE, false)] {
            let Some(e) = CGEvent::new_keyboard_event(self.source.as_deref(), c, down) else { return };
            if c == GLOBE {
                CGEvent::set_type(Some(&e), CGEventType::FlagsChanged);
            }
            CGEvent::set_flags(
                Some(&e),
                if c == GLOBE && !down { CGEventFlags::MaskNonCoalesced } else { fn_flag },
            );
            self.post(&e);
        }
    }

    /// A key such as volume or play, pressed and released.
    pub fn media(&self, key: MediaKey) {
        for state in [0xa_isize, 0xb] {
            let e = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
                NSEventType::SystemDefined,
                NSPoint::new(0.0, 0.0),
                NSEventModifierFlags((state as usize) << 8),
                0.0,
                0,
                None,
                8,
                (key as isize) << 16 | state << 8,
                -1,
            );
            if let Some(e) = e.and_then(|e| e.CGEvent()) {
                self.post(&e);
            }
        }
    }
}

/// Numbers from `IOKit/hidsystem/ev_keymap.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(isize)]
pub enum MediaKey {
    VolumeUp = 0,
    VolumeDown = 1,
    BrightnessUp = 2,
    BrightnessDown = 3,
    Mute = 7,
    Play = 16,
    Next = 17,
    Previous = 18,
    KeyboardBrightnessUp = 21,
    KeyboardBrightnessDown = 22,
}

/// Where the pointer is.
pub fn pointer() -> Option<Point> {
    let e = CGEvent::new(None)?;
    let p = CGEvent::location(Some(&e));
    Some(Point::new(p.x, p.y))
}

fn hardware_button_down(b: u32) -> bool {
    CGEventSource::button_state(CGEventSourceStateID::HIDSystemState, CGMouseButton(b))
}

/// The five common buttons, checked often while the pointer moves.
pub fn any_button_down() -> bool {
    (0..5).any(hardware_button_down)
}

/// Check the whole session and all 32 hardware buttons, even while mou's taps are off.
/// Only used on the main thread just before a restart.
pub fn buttons_idle() -> bool {
    NSEvent::pressedMouseButtons() == 0 && !(0..32).any(hardware_button_down)
}

/// Modifier keys that are down now.
pub fn current_mods() -> Mods {
    crate::event::mods_from(CGEventSource::flags_state(CGEventSourceStateID::HIDSystemState))
}

pub fn warp(p: Point) {
    guard((), || {
        CGWarpMouseCursorPosition(cg_point(p));
        // Without this, macOS ignores the mouse for a quarter of a second.
        CGAssociateMouseAndMouseCursorPosition(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_app_kit::NSEventPhase;

    /// What AppKit makes of an event, which is what apps get.
    fn read(hid: i64, field: CGEventField, phase: Phase, amount: f64) -> objc2::rc::Retained<NSEvent> {
        let e = Poster::new().touch_event(hid, field, phase, amount).unwrap();
        NSEvent::eventWithCGEvent(&e).unwrap()
    }

    #[test]
    fn posted_events_never_hold_back_real_ones() {
        let p = Poster::new();
        let source = p.source.as_deref();
        assert_eq!(CGEventSource::local_events_suppression_interval(source), 0.0);
        let filter = CGEventSource::local_events_filter_during_suppression_state(
            source,
            CGEventSuppressionState::EventSuppressionStateRemoteMouseDrag,
        );
        assert!(filter.contains(CGEventFilterMask::all()), "{filter:?}");
    }

    #[test]
    fn apps_understand_pinch_and_rotation() {
        let e = read(gesture::HID_ZOOM, gesture::ZOOM, Phase::Changed, 0.06);
        assert_eq!((e.r#type(), e.phase()), (NSEventType::Magnify, NSEventPhase::Changed));
        assert!((e.magnification() - 0.06).abs() < 1e-6, "{}", e.magnification());
        let e = read(gesture::HID_ROTATION, gesture::ROTATION, Phase::Began, 4.0);
        assert_eq!((e.r#type(), e.phase()), (NSEventType::Rotate, NSEventPhase::Began));
        let e = read(gesture::HID_ROTATION, gesture::ROTATION, Phase::Changed, 4.0);
        assert!((f64::from(e.rotation()) - 4.0).abs() < 1e-3, "{}", e.rotation());
    }
}
