//! The permission to change events. mou can only ask for it; granting it is up to the user.

use crate::ffi;
use crate::private::find;
use objc2_core_foundation::{CFDictionary, CFRetained, CFString, CFType};

/// The value of a constant that newer systems export.
fn constant(name: &std::ffi::CStr) -> Option<CFRetained<CFString>> {
    let p = find(name)?.cast::<ffi::Ref>();
    // SAFETY: the symbol is a global variable that holds a CFString.
    unsafe { crate::cf::shared(*p) }?.downcast::<CFString>().ok()
}

/// Whether mou may see and change events now. This asks another process, so it can take a moment.
pub fn is_granted() -> bool {
    // SAFETY: takes nothing.
    if unsafe { ffi::AXIsProcessTrusted() } == 0 {
        return false;
    }
    // macOS 27.3 can limit the permission to some apps. mou needs it for all of them.
    if let (Some(key), Some(all)) = (
        constant(c"kAXTrustedCheckOptionTargetBundleIdentifier"),
        constant(c"kAXTrustedCheckTargetAllApplications"),
    ) {
        let options = CFDictionary::<CFString, CFType>::from_slices(&[&*key], &[all.as_ref()]);
        // SAFETY: the dictionary has the documented key and value.
        if unsafe { ffi::AXIsProcessTrustedWithOptions(Some(options.as_opaque())) } == 0 {
            return false;
        }
    }
    const POST_EVENTS: u32 = 0;
    const DENIED: u32 = 1;
    // SAFETY: takes a constant.
    unsafe { ffi::IOHIDCheckAccess(POST_EVENTS) != DENIED }
}

/// The quick form of [`is_granted`], for taps. A tap that stays, or is switched on again, after the user took
/// the permission away can hold up every event of the Mac: no mouse and no keyboard for anyone.
pub fn may_have_taps() -> bool {
    // SAFETY: takes nothing.
    unsafe { ffi::AXIsProcessTrusted() != 0 }
}

crate::private::private_fn! {
    fn responsible = c"responsibility_get_pid_responsible_for_pid"(i32) -> i32
}

/// macOS counts a program that was started by another one, such as a terminal, as a part of that one. The
/// permission of mou is then not used.
pub fn counts_as_another_app() -> bool {
    let me = std::process::id().cast_signed();
    // SAFETY: takes and returns a number.
    responsible().is_some_and(|f| !matches!(unsafe { f(me) }, p if p == me || p <= 0))
}

/// Puts mou into the list in System Settings and shows the system's own message.
pub fn request() -> bool {
    let key = CFString::from_str("AXTrustedCheckOptionPrompt");
    let yes = objc2_core_foundation::CFBoolean::new(true);
    let options = CFDictionary::<CFString, CFType>::from_slices(&[&*key], &[yes.as_ref()]);
    // SAFETY: the dictionary has the documented key and value.
    unsafe { ffi::AXIsProcessTrustedWithOptions(Some(options.as_opaque())) != 0 }
}

pub const SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
