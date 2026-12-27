//! Private functions, looked up at run time. If Apple removes one, only its feature stops working.

use std::ffi::{CStr, c_void};
use std::sync::OnceLock;

/// Finds a function or constant in the libraries that are loaded, or in SkyLight.
pub(crate) fn find(name: &CStr) -> Option<*const c_void> {
    static SKYLIGHT: OnceLock<usize> = OnceLock::new();
    // SAFETY: both strings are valid; loading this system framework runs only Apple's code.
    let library = *SKYLIGHT.get_or_init(|| unsafe {
        libc::dlopen(
            c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight".as_ptr(),
            libc::RTLD_LAZY,
        ) as usize
    });
    // SAFETY: `name` is a valid string and RTLD_DEFAULT is always allowed.
    let mut p = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    if p.is_null() && library != 0 {
        // SAFETY: `library` came from a successful dlopen and is never closed.
        p = unsafe { libc::dlsym(library as *mut c_void, name.as_ptr()) };
    }
    (!p.is_null()).then_some(p.cast_const())
}

/// Declares a private C function. The result is `None` if this macOS does not have it.
macro_rules! private_fn {
    ($(#[$m:meta])* $vis:vis fn $rust:ident = $c:literal ($($a:ty),*) $(-> $r:ty)?) => {
        $(#[$m])*
        $vis fn $rust() -> Option<unsafe extern "C" fn($($a),*) $(-> $r)?> {
            static ADDRESS: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
            let address = (*ADDRESS.get_or_init(|| $crate::private::find($c).map(|p| p as usize)))?;
            // SAFETY: the address is the function with this name, and the signature is the one macOS uses.
            Some(unsafe { std::mem::transmute::<usize, unsafe extern "C" fn($($a),*) $(-> $r)?>(address) })
        }
    };
}
pub(crate) use private_fn;

/// Features that need private functions, for the interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    DeviceOfEvents,
    PointerSpeed,
    WindowUnderPointer,
    FocusFollowsPointer,
    Spaces,
    DockActions,
    DockSwipe,
}

impl Feature {
    pub const ALL: [Self; 7] = [
        Self::DeviceOfEvents,
        Self::PointerSpeed,
        Self::WindowUnderPointer,
        Self::FocusFollowsPointer,
        Self::Spaces,
        Self::DockActions,
        Self::DockSwipe,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Self::DeviceOfEvents => "Settings per device",
            Self::PointerSpeed => "Pointer speed and acceleration",
            Self::WindowUnderPointer => "Settings per app under the pointer",
            Self::FocusFollowsPointer => "Focus follows the pointer",
            Self::Spaces => "Switching spaces",
            Self::DockActions => "Mission Control, App Exposé, and show desktop",
            Self::DockSwipe => "Moving through spaces with the hand",
        }
    }

    pub fn is_available(self) -> bool {
        let names: &[&CStr] = match self {
            Self::DeviceOfEvents => &[c"CGEventCopyIOHIDEvent", c"IOHIDEventGetSenderID"],
            Self::PointerSpeed => &[c"IOHIDEventSystemClientCreate"],
            Self::WindowUnderPointer => {
                &[c"SLSMainConnectionID", c"SLSFindWindowAndOwner", c"SLSConnectionGetPID"]
            }
            Self::FocusFollowsPointer => {
                &[c"_SLPSSetFrontProcessWithOptions", c"SLPSPostEventRecordTo", c"GetProcessForPID"]
            }
            Self::Spaces => &[c"CGSGetSymbolicHotKeyValue", c"CGSIsSymbolicHotKeyEnabled"],
            Self::DockActions => &[c"CoreDockSendNotification"],
            Self::DockSwipe => &[
                c"IOHIDEventCreate",
                c"IOHIDEventSetPhase",
                c"IOHIDEventSetIntegerValue",
                c"IOHIDEventSetFloatValue",
                c"IOHIDEventAppendEvent",
                c"SLEventSetIOHIDEvent",
            ],
        };
        names.iter().all(|n| find(n).is_some())
    }

    pub fn missing() -> Vec<Self> {
        Self::ALL.into_iter().filter(|f| !f.is_available()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_function_is_not_an_error() {
        private_fn!(fn nothing = c"mou_no_such_function" (i32) -> i32);
        assert!(nothing().is_none());
        assert!(find(c"CGEventCreate").is_some());
    }

    #[test]
    fn this_macos_has_everything() {
        assert_eq!(Feature::missing(), []);
    }
}
