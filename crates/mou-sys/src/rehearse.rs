//! Posts events that look like they came from a mouse, to check a running mou without a hand on the mouse.
//! mou ignores them unless it was started for such a check.

use crate::event::{REHEARSED, cg_point, field, flags_from};
use crate::post::pointer;
use crate::private::private_fn;
use mou_core::types::{Button, Mods, Point};
use objc2_core_foundation::{CFArray, CFDictionary, CFRetained, CFString, CFType};
use objc2_core_graphics::{
    CGEvent, CGEventTapLocation, CGEventType, CGMouseButton, CGScrollEventUnit, CGWindowListCopyWindowInfo,
    CGWindowListOption,
};

/// Where events of real devices enter as well.
const PLACE: CGEventTapLocation = CGEventTapLocation::HIDEventTap;

fn post(e: &CGEvent, device: usize) {
    post_with(e, device, Mods::NONE);
}

fn post_with(e: &CGEvent, device: usize, mods: Mods) {
    // A new event copies the modifier keys of the last one, also of the shortcut that was tried before.
    CGEvent::set_flags(Some(e), flags_from(mods));
    CGEvent::set_integer_value_field(Some(e), field::USER_DATA, REHEARSED + device as i64);
    CGEvent::post(PLACE, Some(e));
}

/// One movement of the wheel, in lines.
pub fn wheel(device: usize, lines: i32) {
    wheel_with(device, lines, Mods::NONE);
}

/// Events that are made up do not know which keys are held.
pub fn wheel_with(device: usize, lines: i32, mods: Mods) {
    if let Some(e) = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Line, 1, lines, 0, 0) {
        post_with(&e, device, mods);
    }
}

/// Holds these modifier keys from now on; with none, lets go.
pub fn hold(code: u16, mods: Mods) {
    if let Some(e) = CGEvent::new_keyboard_event(None, code, mods != Mods::NONE) {
        CGEvent::set_type(Some(&e), CGEventType::FlagsChanged);
        CGEvent::set_flags(Some(&e), flags_from(mods));
        CGEvent::post(PLACE, Some(&e));
    }
}

/// Presses or releases a button.
pub fn button(device: usize, b: Button, down: bool) {
    use CGEventType as T;
    let kind = match (b, down) {
        (Button::LEFT, true) => T::LeftMouseDown,
        (Button::LEFT, false) => T::LeftMouseUp,
        (Button::RIGHT, true) => T::RightMouseDown,
        (Button::RIGHT, false) => T::RightMouseUp,
        (_, true) => T::OtherMouseDown,
        (_, false) => T::OtherMouseUp,
    };
    let at = cg_point(pointer().unwrap_or(Point::new(0.0, 0.0)));
    if let Some(e) = CGEvent::new_mouse_event(None, kind, at, CGMouseButton::Center) {
        CGEvent::set_integer_value_field(Some(&e), field::BUTTON, b.0.into());
        CGEvent::set_integer_value_field(Some(&e), field::CLICKS, 1);
        post(&e, device);
    }
}

/// Moves the mouse without a button.
pub fn nudge(device: usize, dx: i64, dy: i64) {
    let at = pointer().unwrap_or(Point::new(0.0, 0.0));
    let to = cg_point(Point::new(at.x + dx as f64, at.y + dy as f64));
    if let Some(e) = CGEvent::new_mouse_event(None, CGEventType::MouseMoved, to, CGMouseButton::Left) {
        CGEvent::set_integer_value_field(Some(&e), field::DELTA_X, dx);
        CGEvent::set_integer_value_field(Some(&e), field::DELTA_Y, dy);
        post(&e, device);
    }
}

/// Moves the mouse while a button other than the left and right one is down.
pub fn drag(device: usize, b: Button, dx: i64, dy: i64) {
    let at = pointer().unwrap_or(Point::new(0.0, 0.0));
    let to = cg_point(Point::new(at.x + dx as f64, at.y + dy as f64));
    if let Some(e) = CGEvent::new_mouse_event(None, CGEventType::OtherMouseDragged, to, CGMouseButton::Center)
    {
        CGEvent::set_integer_value_field(Some(&e), field::BUTTON, b.0.into());
        CGEvent::set_integer_value_field(Some(&e), field::DELTA_X, dx);
        CGEvent::set_integer_value_field(Some(&e), field::DELTA_Y, dy);
        post(&e, device);
    }
}

private_fn!(fn main_connection = c"SLSMainConnectionID" () -> i32);
private_fn!(fn current_space = c"SLSGetActiveSpace" (i32) -> u64);

/// The number of the space on the screen.
pub fn active_space() -> Option<u64> {
    let (connection, space) = (main_connection()?, current_space()?);
    // SAFETY: plain values.
    Some(unsafe { space(connection()) })
}

/// Whether Mission Control or App Exposé is open: only then does the window manager show windows above
/// those of the apps.
pub fn overview_is_open() -> bool {
    let list = CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly, 0);
    let Some(list) = list else { return false };
    // SAFETY: the list holds dictionaries with strings as keys.
    let list = unsafe { CFRetained::cast_unchecked::<CFArray<CFDictionary<CFString, CFType>>>(list) };
    let owner = CFString::from_static_str("kCGWindowOwnerName");
    let layer = CFString::from_static_str("kCGWindowLayer");
    let is_overview = |w: CFRetained<CFDictionary<CFString, CFType>>| {
        w.get(&owner).and_then(|n| crate::cf::to_text(&n)).is_some_and(|n| n == "WindowManager")
            && w.get(&layer).and_then(|n| crate::cf::to_i64(&n)).is_some_and(|n| n > 0)
    };
    list.iter().any(is_overview)
}

/// Presses and releases a key with modifiers.
pub fn key(code: u16, mods: Mods) {
    for down in [true, false] {
        if let Some(e) = CGEvent::new_keyboard_event(None, code, down) {
            CGEvent::set_flags(Some(&e), flags_from(mods));
            CGEvent::post(PLACE, Some(&e));
        }
    }
}
