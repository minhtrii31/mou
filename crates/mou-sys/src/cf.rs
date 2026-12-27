//! Small helpers for CoreFoundation values.

use objc2_core_foundation::{CFBoolean, CFNumber, CFRetained, CFString, CFType};
use std::ffi::c_void;
use std::ptr::NonNull;

/// Takes ownership of an object that a "Copy" or "Create" function returned.
///
/// # Safety
/// `p` must be null or a CoreFoundation object the caller owns one reference to.
pub(crate) unsafe fn owned(p: *const c_void) -> Option<CFRetained<CFType>> {
    let p = NonNull::new(p.cast_mut().cast::<CFType>())?;
    // SAFETY: the caller guarantees an owned, valid object.
    Some(unsafe { CFRetained::from_raw(p) })
}

/// Shares an object that a "Get" function returned.
///
/// # Safety
/// `p` must be null or a valid CoreFoundation object.
pub(crate) unsafe fn shared(p: *const c_void) -> Option<CFRetained<CFType>> {
    let p = NonNull::new(p.cast_mut().cast::<CFType>())?;
    // SAFETY: the caller guarantees a valid object; this adds its own reference.
    Some(unsafe { CFRetained::retain(p) })
}

pub(crate) fn ptr<T: ?Sized>(v: &T) -> *const c_void {
    std::ptr::from_ref(v).cast()
}

pub fn to_i64(v: &CFType) -> Option<i64> {
    v.downcast_ref::<CFNumber>()
        .and_then(CFNumber::as_i64)
        .or_else(|| v.downcast_ref::<CFBoolean>().map(|b| b.as_bool().into()))
}

pub fn to_text(v: &CFType) -> Option<String> {
    v.downcast_ref::<CFString>().map(ToString::to_string)
}
