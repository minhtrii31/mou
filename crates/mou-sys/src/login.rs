//! Launch at login, through the system's own service. Nothing is written to `~/Library/LaunchAgents`.

use objc2_service_management::{SMAppService, SMAppServiceStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginItem {
    Off,
    On,
    /// The user has switched it off in System Settings.
    NeedsApproval,
    /// macOS does not know the app, for example because it does not run from a bundle.
    Unavailable,
}

pub fn status() -> LoginItem {
    // SAFETY: both calls only read.
    match unsafe { SMAppService::mainAppService().status() } {
        SMAppServiceStatus::Enabled => LoginItem::On,
        SMAppServiceStatus::RequiresApproval => LoginItem::NeedsApproval,
        SMAppServiceStatus::NotRegistered => LoginItem::Off,
        // macOS also says this about an app that was never a login item.
        _ if objc2_foundation::NSBundle::mainBundle().bundleIdentifier().is_some() => LoginItem::Off,
        _ => LoginItem::Unavailable,
    }
}

pub fn set(on: bool) -> Result<(), String> {
    // SAFETY: registers or unregisters only the calling app itself.
    let r = unsafe {
        let s = SMAppService::mainAppService();
        if on { s.registerAndReturnError() } else { s.unregisterAndReturnError() }
    };
    r.map_err(|e| e.localizedDescription().to_string())
}

pub fn open_settings() {
    // SAFETY: only opens a window.
    unsafe { SMAppService::openSystemSettingsLoginItems() };
}
