//! Reading and changing CoreGraphics events.

use crate::cf;
use crate::ffi::Ref;
use crate::private::private_fn;
use mou_core::engine::{AxisDelta, Kind, ScrollOut, WheelInput};
use mou_core::types::{Button, DeviceId, Mods, Point};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGEvent, CGEventField, CGEventFlags, CGEventType};

private_fn!(fn copy_hid_event = c"CGEventCopyIOHIDEvent" (Ref) -> Ref);
private_fn!(fn sender_id = c"IOHIDEventGetSenderID" (Ref) -> u64);
private_fn!(fn hid_float = c"IOHIDEventGetFloatValue" (Ref, u32) -> f64);
private_fn!(fn set_hid_float = c"IOHIDEventSetFloatValue" (Ref, u32, f64));
private_fn!(fn hid_type = c"IOHIDEventGetType" (Ref) -> u32);

/// Marks events that mou posted, in the field that is free for such use.
pub const TAG: i64 = 0x6d6f_7531;

/// Marks events of [`crate::rehearse`]; the number of the pretended device is added.
pub(crate) const REHEARSED: i64 = 0x6d6f_7540;

pub(crate) mod field {
    use super::CGEventField as F;
    pub const CLICKS: F = F(1);
    pub const BUTTON: F = F(3);
    pub const DELTA_X: F = F(4);
    pub const DELTA_Y: F = F(5);
    pub const SOURCE_PID: F = F(41);
    pub const USER_DATA: F = F(42);
    pub const CONTINUOUS: F = F(88);
    pub const SCROLL_PHASE: F = F(99);
    pub const MOMENTUM_PHASE: F = F(123);
    pub const LINES: [F; 2] = [F(11), F(12)];
    pub const FIXED: [F; 2] = [F(93), F(94)];
    pub const POINTS: [F; 2] = [F(96), F(97)];
}

const HID_SCROLL: u32 = 6;
/// Vertical, then horizontal.
const HID_SCROLL_FIELDS: [u32; 2] = [HID_SCROLL << 16 | 1, HID_SCROLL << 16];

/// An event inside a tap callback.
#[derive(Clone, Copy)]
pub struct RawEvent<'a> {
    event: &'a CGEvent,
    kind: CGEventType,
}

pub(crate) fn mods_from(f: CGEventFlags) -> Mods {
    let mut m = Mods::NONE;
    for (flag, one) in FLAGS {
        if f.contains(flag) {
            m = m.with(one);
        }
    }
    m
}

pub(crate) fn flags_from(m: Mods) -> CGEventFlags {
    FLAGS.iter().filter(|(_, one)| m.has(*one)).fold(CGEventFlags(0), |f, (flag, _)| f | *flag)
}

const FLAGS: [(CGEventFlags, Mods); 4] = [
    (CGEventFlags::MaskCommand, Mods::CMD),
    (CGEventFlags::MaskShift, Mods::SHIFT),
    (CGEventFlags::MaskAlternate, Mods::OPTION),
    (CGEventFlags::MaskControl, Mods::CTRL),
];

impl<'a> RawEvent<'a> {
    pub(crate) fn new(event: &'a CGEvent, kind: CGEventType) -> Self {
        Self { event, kind }
    }

    fn int(&self, f: CGEventField) -> i64 {
        CGEvent::integer_value_field(Some(self.event), f)
    }

    fn set_int(&self, f: CGEventField, v: i64) {
        CGEvent::set_integer_value_field(Some(self.event), f, v);
    }

    fn float(&self, f: CGEventField) -> f64 {
        CGEvent::double_value_field(Some(self.event), f)
    }

    /// Posted by mou.
    pub fn is_ours(&self) -> bool {
        self.int(field::USER_DATA) == TAG
    }

    /// Posted by [`crate::rehearse`]: the number of the device it pretends to be.
    pub fn rehearsed(&self) -> Option<usize> {
        let n = self.int(field::USER_DATA) - REHEARSED;
        (0..2).contains(&n).then_some(n as usize)
    }

    /// How far it scrolls, in pixels (vertical, horizontal).
    pub fn scroll_points(&self) -> [f64; 2] {
        field::POINTS.map(|f| self.float(f))
    }

    /// Posted by some program instead of coming from a device.
    pub fn is_synthetic(&self) -> bool {
        self.int(field::SOURCE_PID) != 0
    }

    /// Pointer movement, with or without a button.
    pub fn is_motion(&self) -> bool {
        use CGEventType as T;
        matches!(self.kind, T::MouseMoved | T::LeftMouseDragged | T::RightMouseDragged | T::OtherMouseDragged)
    }

    pub fn mods(&self) -> Mods {
        mods_from(CGEvent::flags(Some(self.event)))
    }

    pub fn position(&self) -> Point {
        let p = CGEvent::location(Some(self.event));
        Point::new(p.x, p.y)
    }

    /// Raw event timestamp. On this platform it matches IOHIDValueGetTimeStamp in Mach ticks.
    pub fn timestamp(&self) -> u64 {
        CGEvent::timestamp(Some(self.event))
    }

    /// The device that sent it, and the wheel values before macOS changed them (vertical, horizontal).
    pub fn hardware(&self) -> (Option<DeviceId>, [f64; 2]) {
        let mut raw = [0.0; 2];
        let (Some(copy), Some(sender)) = (copy_hid_event(), sender_id()) else { return (None, raw) };
        // SAFETY: the event is valid during the callback, and a "Copy" function returns an owned object.
        let Some(hid) = (unsafe { cf::owned(copy(cf::ptr(self.event))) }) else { return (None, raw) };
        let hid = cf::ptr(&*hid);
        // SAFETY: `hid` is a valid HID event for the rest of this function.
        let id = unsafe { sender(hid) };
        if self.kind == CGEventType::ScrollWheel
            && let (Some(kind), Some(float)) = (hid_type(), hid_float())
        {
            // SAFETY: as above; the fields belong to the type that is checked first.
            unsafe {
                if kind(hid) == HID_SCROLL {
                    raw = HID_SCROLL_FIELDS.map(|f| float(hid, f));
                }
            }
        }
        ((id != 0).then_some(DeviceId(id)), raw)
    }

    /// What the engine needs to know. `None` for events that do not concern it. `raw` comes from
    /// [`RawEvent::hardware`]; `natural` says whether macOS flips scrolling.
    pub fn decode(&self, raw: [f64; 2], natural: bool) -> Option<Kind> {
        use CGEventType as T;
        let button = || Button(self.int(field::BUTTON).clamp(0, 31) as u32);
        let clicks = || self.int(field::CLICKS).clamp(1, 255) as u8;
        let moved =
            |drag| Kind::Move { dx: self.float(field::DELTA_X), dy: self.float(field::DELTA_Y), drag };
        Some(match self.kind {
            T::LeftMouseDown => Kind::Down { button: Button::LEFT, clicks: clicks() },
            T::RightMouseDown => Kind::Down { button: Button::RIGHT, clicks: clicks() },
            T::OtherMouseDown => Kind::Down { button: button(), clicks: clicks() },
            T::LeftMouseUp => Kind::Up { button: Button::LEFT },
            T::RightMouseUp => Kind::Up { button: Button::RIGHT },
            T::OtherMouseUp => Kind::Up { button: button() },
            T::MouseMoved => moved(None),
            T::LeftMouseDragged => moved(Some(Button::LEFT)),
            T::RightMouseDragged => moved(Some(Button::RIGHT)),
            T::OtherMouseDragged => moved(Some(button())),
            T::FlagsChanged => Kind::Mods,
            T::ScrollWheel => Kind::Wheel(self.wheel(raw, natural)),
            _ => return None,
        })
    }

    fn wheel(&self, raw: [f64; 2], natural: bool) -> WheelInput {
        let continuous = self.int(field::CONTINUOUS) != 0;
        let fingers = self.int(field::SCROLL_PHASE) != 0;
        let gesture = fingers || self.int(field::MOMENTUM_PHASE) != 0;
        let mut axes = [0, 1].map(|i| {
            let points = self.float(field::POINTS[i]);
            let whole = self.int(field::LINES[i]) as f64;
            let fixed = self.float(field::FIXED[i]);
            AxisDelta { notches: 0.0, lines: if fixed != 0.0 { fixed } else { whole }, whole, points }
        });
        let mut raw = raw;
        // With Shift, macOS may already have turned a vertical wheel into horizontal scrolling. Undo that:
        // what Shift does is up to the settings.
        let empty = |a: &AxisDelta| a.lines == 0.0 && a.points == 0.0;
        if raw[0] != 0.0 && raw[1] == 0.0 && empty(&axes[0]) && !empty(&axes[1]) {
            axes.swap(0, 1);
        }
        for (a, r) in axes.iter_mut().zip(&mut raw) {
            let sign = if a.lines != 0.0 { a.lines } else { a.points };
            if sign != 0.0 && *r != 0.0 && !gesture {
                a.notches = r.abs().copysign(sign);
            }
        }
        WheelInput { vertical: axes[0], horizontal: axes[1], continuous, gesture, fingers, flipped: natural }
    }

    // ---- changes ----

    /// Turns a press, release, or drag into the same thing for another button.
    pub fn set_button(&self, b: Button) {
        use CGEventType as T;
        let kinds: [[T; 3]; 3] = [
            [T::LeftMouseDown, T::RightMouseDown, T::OtherMouseDown],
            [T::LeftMouseUp, T::RightMouseUp, T::OtherMouseUp],
            [T::LeftMouseDragged, T::RightMouseDragged, T::OtherMouseDragged],
        ];
        if let Some(row) = kinds.iter().find(|r| r.contains(&self.kind)) {
            CGEvent::set_type(Some(self.event), row[b.0.min(2) as usize]);
            self.set_int(field::BUTTON, b.0.into());
        }
    }

    /// Turns a drag into plain movement.
    pub fn set_plain_move(&self) {
        CGEvent::set_type(Some(self.event), CGEventType::MouseMoved);
        self.set_int(field::BUTTON, 0);
    }

    pub fn add_mods(&self, m: Mods) {
        if !m.is_empty() {
            let f = CGEvent::flags(Some(self.event)) | flags_from(m);
            CGEvent::set_flags(Some(self.event), f);
        }
    }

    pub fn set_scroll(&self, s: &ScrollOut) {
        let before = [0, 1].map(|i| self.float(field::FIXED[i]));
        write_scroll(self.event, s);
        let all = flags_from(Mods::CMD.with(Mods::SHIFT).with(Mods::OPTION).with(Mods::CTRL));
        let other = CGEvent::flags(Some(self.event)).0 & !all.0;
        CGEvent::set_flags(Some(self.event), CGEventFlags(other) | flags_from(s.mods));
        // Some apps read the hardware event inside, so it has to agree.
        let (Some(copy), Some(kind), Some(get), Some(set)) =
            (copy_hid_event(), hid_type(), hid_float(), set_hid_float())
        else {
            return;
        };
        // SAFETY: the event is valid during the callback, and a "Copy" function returns an owned object.
        let Some(hid) = (unsafe { cf::owned(copy(cf::ptr(self.event))) }) else { return };
        let hid = cf::ptr(&*hid);
        let after = [s.vertical.exact, s.horizontal.exact];
        for i in 0..2 {
            // SAFETY: `hid` is a valid event, and the fields are only used if it is a scroll event.
            unsafe {
                if kind(hid) == HID_SCROLL {
                    let f = HID_SCROLL_FIELDS[i];
                    let old = get(hid, f);
                    let new = if before[i] != 0.0 { old * after[i] / before[i] } else { after[i] };
                    set(hid, f, new);
                }
            }
        }
    }
}

/// Writes all representations of the distance.
pub(crate) fn write_scroll(event: &CGEvent, s: &ScrollOut) {
    let set = |f, v| CGEvent::set_integer_value_field(Some(event), f, v);
    set(field::CONTINUOUS, s.continuous.into());
    for (i, a) in [s.vertical, s.horizontal].into_iter().enumerate() {
        // Setting the whole lines changes the other two, so it comes first.
        set(field::LINES[i], a.lines);
        CGEvent::set_double_value_field(Some(event), field::FIXED[i], a.exact);
        set(field::POINTS[i], a.points);
    }
}

pub(crate) fn cg_point(p: Point) -> CGPoint {
    CGPoint { x: p.x, y: p.y }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mou_core::engine::AxisOut;
    use objc2_core_foundation::CFRetained;
    use objc2_core_graphics::{CGMouseButton, CGScrollEventUnit};

    fn wheel(lines: i32) -> CFRetained<CGEvent> {
        CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Line, 2, lines, 0, 0).unwrap()
    }

    #[test]
    fn scroll_values_survive_a_round_trip() {
        let e = wheel(1);
        let r = RawEvent::new(&e, CGEventType::ScrollWheel);
        let Some(Kind::Wheel(w)) = r.decode([1.0, 0.0], false) else { panic!() };
        assert_eq!((w.vertical.notches, w.vertical.lines, w.continuous), (1.0, 1.0, false));
        let axis = AxisOut { lines: -3, points: -31, exact: -3.1 };
        r.set_scroll(&ScrollOut {
            vertical: axis,
            horizontal: AxisOut::default(),
            continuous: true,
            phase: None,
            momentum: false,
            mods: Mods::SHIFT,
        });
        assert_eq!(r.int(field::LINES[0]), -3);
        assert_eq!(r.int(field::POINTS[0]), -31);
        assert!((r.float(field::FIXED[0]) + 3.1).abs() < 0.001);
        assert_eq!((r.int(field::CONTINUOUS), r.mods()), (1, Mods::SHIFT));
    }

    #[test]
    fn fingers_and_their_momentum_are_told_apart() {
        for (phase, momentum, expected) in
            [(0, 0, (false, false)), (2, 0, (true, true)), (0, 2, (true, false))]
        {
            let e = wheel(1);
            CGEvent::set_integer_value_field(Some(&e), field::SCROLL_PHASE, phase);
            CGEvent::set_integer_value_field(Some(&e), field::MOMENTUM_PHASE, momentum);
            let before = CGEvent::new_data(None, Some(&e)).unwrap().to_vec();
            let r = RawEvent::new(&e, CGEventType::ScrollWheel);
            let (_, raw) = r.hardware();
            let Some(Kind::Wheel(w)) = r.decode(raw, true) else { panic!() };
            assert_eq!((w.gesture, w.fingers), expected);
            // Looking at an event, and adding no keys, leaves every byte of it alone.
            r.add_mods(Mods::NONE);
            assert_eq!(CGEvent::new_data(None, Some(&e)).unwrap().to_vec(), before);
        }
    }

    #[test]
    fn the_notch_keeps_the_direction_of_the_event() {
        let e = wheel(-2);
        let r = RawEvent::new(&e, CGEventType::ScrollWheel);
        let Some(Kind::Wheel(w)) = r.decode([1.0, 0.0], true) else { panic!() };
        assert_eq!((w.vertical.notches, w.flipped), (-1.0, true));
    }

    #[test]
    fn a_wheel_that_macos_turned_sideways_is_turned_back() {
        let e = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Line, 2, 0, 1, 0).unwrap();
        let r = RawEvent::new(&e, CGEventType::ScrollWheel);
        let Some(Kind::Wheel(w)) = r.decode([1.0, 0.0], false) else { panic!() };
        assert_eq!((w.vertical.notches, w.horizontal.lines), (1.0, 0.0));
    }

    #[test]
    fn buttons_can_be_changed() {
        let p = CGPoint { x: 1.0, y: 2.0 };
        let e = CGEvent::new_mouse_event(None, CGEventType::LeftMouseDown, p, CGMouseButton::Left).unwrap();
        let r = RawEvent::new(&e, CGEventType::LeftMouseDown);
        r.set_button(Button::BACK);
        assert_eq!(CGEvent::r#type(Some(&e)), CGEventType::OtherMouseDown);
        let r = RawEvent::new(&e, CGEventType::OtherMouseDown);
        assert_eq!(r.decode([0.0; 2], false), Some(Kind::Down { button: Button::BACK, clicks: 1 }));
    }
}
