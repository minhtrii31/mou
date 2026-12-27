//! Running apps.

use mou_core::types::AppInfo;
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_foundation::NSString;

/// The executable of a process, for programs that are not apps.
pub fn executable(pid: i32) -> Option<String> {
    let mut buffer = vec![0_u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer and its size match.
    let n = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    buffer.truncate(usize::try_from(n).ok().filter(|n| *n > 0)?);
    String::from_utf8(buffer).ok()
}

pub fn info(pid: i32) -> Option<AppInfo> {
    let path = executable(pid).unwrap_or_default();
    let bundle_id = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .and_then(|a| a.bundleIdentifier())
        .map(|b| b.to_string())
        .unwrap_or_default();
    if path.is_empty() && bundle_id.is_empty() {
        return None;
    }
    let name = path.rsplit('/').next().unwrap_or_default().to_string();
    Some(AppInfo { bundle_id, name, path })
}

/// The app that gets keyboard input.
pub fn frontmost() -> Option<(i32, AppInfo)> {
    let pid = NSWorkspace::sharedWorkspace().frontmostApplication()?.processIdentifier();
    Some((pid, info(pid)?))
}

/// The name that people know a process by.
pub fn title(pid: i32) -> Option<String> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .and_then(|a| a.localizedName())
        .map(|n| n.to_string())
        .or_else(|| Some(info(pid)?.name))
        .filter(|n| !n.is_empty())
}

/// Processes of an app.
pub fn pids(bundle_id: &str) -> Vec<i32> {
    NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(bundle_id))
        .iter()
        .map(|a| a.processIdentifier())
        .filter(|p| *p > 0)
        .collect()
}

/// Asks an app to quit. With `force`, macOS ends it at once.
pub fn quit(pid: i32, force: bool) -> bool {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .is_some_and(|a| if force { a.forceTerminate() } else { a.terminate() })
}

/// Where macOS knows copies of an app.
pub fn locations(bundle_id: &str) -> Vec<std::path::PathBuf> {
    NSWorkspace::sharedWorkspace()
        .URLsForApplicationsWithBundleIdentifier(&NSString::from_str(bundle_id))
        .iter()
        .filter_map(|u| Some(u.path()?.to_string().into()))
        .collect()
}

/// The name that people know an app by, from its bundle ID or path. `None` if this Mac does not have it.
pub fn name_of(id: &str) -> Option<String> {
    let path = if id.starts_with('/') { id.into() } else { locations(id).into_iter().next()? };
    let text = NSString::from_str(&path.to_string_lossy());
    let files = objc2_foundation::NSFileManager::defaultManager();
    let name = files.fileExistsAtPath(&text).then(|| files.displayNameAtPath(&text).to_string())?;
    Some(name.strip_suffix(".app").map_or_else(|| name.clone(), String::from))
}

/// The bundle ID of an app at a path.
pub fn id_at(path: &str) -> Option<String> {
    let b = objc2_foundation::NSBundle::bundleWithPath(&NSString::from_str(path))?;
    Some(b.bundleIdentifier()?.to_string())
}

/// Running apps with a Dock icon, as (name, bundle ID), sorted by name.
pub fn list() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|a| a.activationPolicy() == objc2_app_kit::NSApplicationActivationPolicy::Regular)
        .filter_map(|a| Some((a.localizedName()?.to_string(), a.bundleIdentifier()?.to_string())))
        .collect();
    out.sort_by_key(|(n, _)| n.to_lowercase());
    out.dedup();
    out
}
