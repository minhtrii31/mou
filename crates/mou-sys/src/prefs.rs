//! Settings of macOS that mou has to know. It never writes them.

use mou_core::types::Ns;
use objc2_app_kit::NSEvent;
use objc2_core_foundation::{
    CFBoolean, CFPreferencesAppSynchronize, CFPreferencesCopyAppValue, CFString, kCFPreferencesAnyApplication,
};

/// Whether "Natural scrolling" is on.
pub fn natural_scrolling() -> bool {
    // SAFETY: reads a constant string of the framework.
    let any = unsafe { kCFPreferencesAnyApplication };
    CFPreferencesAppSynchronize(any);
    CFPreferencesCopyAppValue(&CFString::from_str("com.apple.swipescrolldirection"), any)
        .and_then(|v| {
            v.downcast_ref::<CFBoolean>()
                .map(CFBoolean::as_bool)
                .or_else(|| Some(crate::cf::to_i64(&v)? != 0))
        })
        // This is what macOS does without a stored value.
        .unwrap_or(true)
}

/// Delay and interval of the key repeat.
pub fn key_repeat() -> (Ns, Ns) {
    let ns = |s: f64| (s.clamp(0.01, 5.0) * 1e9) as Ns;
    (ns(NSEvent::keyRepeatDelay()), ns(NSEvent::keyRepeatInterval()))
}

/// Major and minor version of macOS.
pub fn macos_version() -> (u32, u32) {
    let v = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion();
    (v.majorVersion as u32, v.minorVersion as u32)
}

/// How many instructions this process has executed. Unlike the time, this does not depend on which kind of core it ran on.
#[cfg(debug_assertions)]
pub fn instructions() -> u64 {
    // SAFETY: as in `resources`.
    unsafe {
        let mut u: libc::rusage_info_v4 = std::mem::zeroed();
        libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, (&raw mut u).cast());
        u.ri_instructions
    }
}

/// Memory that only this process uses, in bytes, and the CPU time it has used so far.
pub fn resources() -> (u64, Ns) {
    // SAFETY: both calls only fill the buffers of the right type that are passed; all zeroes is a valid
    // `rusage_info_v4`.
    unsafe {
        let mut u: libc::rusage_info_v4 = std::mem::zeroed();
        let ok = libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, (&raw mut u).cast()) == 0;
        let mut base = crate::ffi::Timebase::default();
        crate::ffi::mach_timebase_info(&raw mut base);
        if !ok || base.denom == 0 {
            return (0, 0);
        }
        let ns = |t: u64| (u128::from(t) * u128::from(base.numer) / u128::from(base.denom)) as Ns;
        (u.ri_phys_footprint, ns(u.ri_user_time + u.ri_system_time))
    }
}

/// For example "27.3.1 (26C91)".
pub fn macos_build() -> String {
    let all = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersionString().to_string();
    all.trim_start_matches("Version ").replace("Build ", "")
}
