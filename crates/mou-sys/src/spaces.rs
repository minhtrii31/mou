//! Mission Control, spaces, and other things the Dock does.

use crate::ffi::Ref;
use crate::post::Poster;
use crate::private::private_fn;
use mou_core::types::Mods;
use objc2_core_foundation::CFString;

private_fn!(fn dock_notification = c"CoreDockSendNotification" (Ref, i32) -> i32);
private_fn!(fn hotkey_value = c"CGSGetSymbolicHotKeyValue" (i32, *mut u16, *mut u16, *mut u32) -> i32);
private_fn!(fn hotkey_enabled = c"CGSIsSymbolicHotKeyEnabled" (i32) -> bool);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockAction {
    MissionControl,
    AppExpose,
    ShowDesktop,
    Launchpad,
}

pub fn dock(a: DockAction) -> bool {
    let name = match a {
        DockAction::MissionControl => "com.apple.expose.awake",
        DockAction::AppExpose => "com.apple.expose.front.awake",
        DockAction::ShowDesktop => "com.apple.showdesktop.awake",
        DockAction::Launchpad => "com.apple.launchpad.toggle",
    };
    let name = CFString::from_str(name);
    // SAFETY: the name is a valid string.
    dock_notification().is_some_and(|f| unsafe { f(crate::cf::ptr(&*name), 0) == 0 })
}

/// Shortcuts that macOS itself defines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum SystemShortcut {
    SpaceLeft = 79,
    SpaceRight = 81,
    LookUp = 70,
    NextWindow = 27,
    ScreenshotScreen = 28,
    ScreenshotArea = 30,
    ScreenshotTools = 184,
    Spotlight = 64,
    NotificationCenter = 163,
}

/// The key and modifiers of a shortcut in System Settings, or `None` if it is switched off there.
fn shortcut(s: SystemShortcut) -> Option<(u16, Mods)> {
    let (value, enabled) = (hotkey_value()?, hotkey_enabled()?);
    let (mut character, mut code, mut flags) = (0_u16, 0_u16, 0_u32);
    // SAFETY: plain values and valid out parameters.
    let ok = unsafe {
        enabled(s as i32) && value(s as i32, &raw mut character, &raw mut code, &raw mut flags) == 0
    };
    const NO_KEY: u16 = 0xffff;
    (ok && code != NO_KEY)
        .then(|| (code, crate::event::mods_from(objc2_core_graphics::CGEventFlags(flags.into()))))
}

/// Presses a system shortcut the way the user has set it up. Returns false if it is switched off in
/// System Settings; mou does not switch it on, because that would change the user's settings.
pub fn press(poster: &Poster, s: SystemShortcut) -> bool {
    let Some((code, mods)) = shortcut(s) else {
        // macOS leaves this one off until people choose keys for it, but it always listens to globe-N.
        const N: u16 = 0x2d;
        if s == SystemShortcut::NotificationCenter {
            poster.globe(N);
            return true;
        }
        return false;
    };
    const CODES: [(Mods, u16); 4] =
        [(Mods::CTRL, 0x3b), (Mods::OPTION, 0x3a), (Mods::SHIFT, 0x38), (Mods::CMD, 0x37)];
    let used = CODES.iter().filter(|(m, _)| mods.has(*m));
    let mut now = Mods::NONE;
    for (m, c) in used.clone() {
        now = now.with(*m);
        poster.key(*c, true, now, true, false);
    }
    poster.key(code, true, mods, false, false);
    poster.key(code, false, mods, false, false);
    for (m, c) in used.rev() {
        now = now.without(*m);
        poster.key(*c, false, now, true, false);
    }
    true
}
