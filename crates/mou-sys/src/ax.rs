//! Accessibility: looking at and changing interface elements of other apps. Every call can block until the
//! other app answers, so none of this may run on the event or main thread.

use crate::cf;
use crate::ffi::{self, AX_POINT, AX_SIZE};
use crate::window::ax_window_id;
use mou_core::types::{Point, Rect};
use objc2_core_foundation::{CFArray, CFBoolean, CFRetained, CFString, CFType, CGPoint, CGSize};
use std::collections::HashMap;

/// An interface element of some app.
pub struct Element(CFRetained<CFType>);

const TIMEOUT_SECONDS: f32 = 0.5;

impl Element {
    /// # Safety
    /// `p` must be null or an owned `AXUIElement`.
    unsafe fn from_owned(p: ffi::Ref) -> Option<Self> {
        // SAFETY: the caller guarantees an owned element.
        let e = unsafe { cf::owned(p) }?;
        // SAFETY: `e` is a valid element.
        unsafe { ffi::AXUIElementSetMessagingTimeout(cf::ptr(&*e), TIMEOUT_SECONDS) };
        Some(Self(e))
    }

    fn ptr(&self) -> ffi::Ref {
        cf::ptr(&*self.0)
    }

    pub fn app(pid: i32) -> Option<Self> {
        // SAFETY: a "Create" function returns an owned element.
        unsafe { Self::from_owned(ffi::AXUIElementCreateApplication(pid)) }
    }

    pub fn at(p: Point) -> Option<Self> {
        let mut out = std::ptr::null();
        // SAFETY: the system-wide element is valid during the call; on success `out` is an owned element.
        unsafe {
            let system = Self::from_owned(ffi::AXUIElementCreateSystemWide())?;
            let r = ffi::AXUIElementCopyElementAtPosition(system.ptr(), p.x as f32, p.y as f32, &raw mut out);
            if r == 0 { Self::from_owned(out) } else { None }
        }
    }

    fn value(&self, attribute: &str) -> Option<CFRetained<CFType>> {
        let mut out = std::ptr::null();
        let name = CFString::from_str(attribute);
        // SAFETY: the element is valid; on success `out` is an owned object.
        unsafe {
            if ffi::AXUIElementCopyAttributeValue(self.ptr(), &name, &raw mut out) == 0 {
                cf::owned(out)
            } else {
                None
            }
        }
    }

    fn set(&self, attribute: &str, value: &CFType) -> bool {
        // SAFETY: the element and value are valid.
        unsafe {
            ffi::AXUIElementSetAttributeValue(self.ptr(), &CFString::from_str(attribute), cf::ptr(value)) == 0
        }
    }

    pub fn text(&self, attribute: &str) -> Option<String> {
        cf::to_text(&*self.value(attribute)?)
    }

    pub fn flag(&self, attribute: &str) -> Option<bool> {
        self.value(attribute)?.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool)
    }

    pub fn set_flag(&self, attribute: &str, on: bool) -> bool {
        self.set(attribute, CFBoolean::new(on).as_ref())
    }

    pub fn element(&self, attribute: &str) -> Option<Self> {
        let v = self.value(attribute)?;
        // SAFETY: takes nothing and returns a number.
        (objc2_core_foundation::CFGetTypeID(Some(&*v)) == unsafe { ffi::AXUIElementGetTypeID() })
            .then_some(Self(v))
    }

    pub fn elements(&self, attribute: &str) -> Vec<Self> {
        let Some(list) = self.value(attribute).and_then(|v| v.downcast::<CFArray>().ok()) else {
            return Vec::new();
        };
        // SAFETY: accessibility arrays hold CoreFoundation objects.
        let list = unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(list) };
        // SAFETY: takes nothing and returns a number.
        let kind = unsafe { ffi::AXUIElementGetTypeID() };
        list.iter().filter(|e| objc2_core_foundation::CFGetTypeID(Some(&**e)) == kind).map(Self).collect()
    }

    fn actions(&self) -> Vec<String> {
        let mut out = std::ptr::null();
        // SAFETY: the element is valid; on success `out` is an owned array.
        let list = unsafe {
            if ffi::AXUIElementCopyActionNames(self.ptr(), &raw mut out) == 0 { cf::owned(out) } else { None }
        };
        let Some(list) = list.and_then(|v| v.downcast::<CFArray>().ok()) else { return Vec::new() };
        // SAFETY: accessibility arrays hold CoreFoundation objects.
        let list = unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(list) };
        list.iter().filter_map(|a| cf::to_text(&a)).collect()
    }

    pub fn perform(&self, action: &str) -> bool {
        // SAFETY: the element is valid.
        unsafe { ffi::AXUIElementPerformAction(self.ptr(), &CFString::from_str(action)) == 0 }
    }

    pub fn window_id(&self) -> Option<u32> {
        let mut id = 0;
        // SAFETY: the element is valid and `id` is a valid out parameter.
        (unsafe { ax_window_id()?(self.ptr(), &raw mut id) } == 0 && id != 0).then_some(id)
    }

    fn frame(&self) -> Option<Rect> {
        let (p, s) = (self.value("AXPosition")?, self.value("AXSize")?);
        let mut point = CGPoint { x: 0.0, y: 0.0 };
        let mut size = CGSize { width: 0.0, height: 0.0 };
        // SAFETY: both values are checked by the function against the requested type, and the out parameters
        // have that type.
        let ok = unsafe {
            let kind = ffi::AXValueGetTypeID();
            objc2_core_foundation::CFGetTypeID(Some(&*p)) == kind
                && objc2_core_foundation::CFGetTypeID(Some(&*s)) == kind
                && ffi::AXValueGetValue(cf::ptr(&*p), AX_POINT, (&raw mut point).cast()) != 0
                && ffi::AXValueGetValue(cf::ptr(&*s), AX_SIZE, (&raw mut size).cast()) != 0
        };
        ok.then_some(Rect { x: point.x, y: point.y, w: size.width, h: size.height })
    }

    fn set_frame(&self, r: Rect) {
        let point = CGPoint { x: r.x, y: r.y };
        let size = CGSize { width: r.w, height: r.h };
        // SAFETY: the pointers match the given types; "Create" functions return owned objects.
        let (point, size) = unsafe {
            (
                cf::owned(ffi::AXValueCreate(AX_POINT, (&raw const point).cast())),
                cf::owned(ffi::AXValueCreate(AX_SIZE, (&raw const size).cast())),
            )
        };
        let (Some(point), Some(size)) = (point, size) else { return };
        // A window near the edge may refuse to grow before it has moved, and the other way round.
        self.set("AXSize", &size);
        self.set("AXPosition", &point);
        self.set("AXSize", &size);
    }
}

/// The window that belongs to a point: the one under it, or a parent of the element there.
fn window_at(p: Point) -> Option<Element> {
    let e = Element::at(p)?;
    if e.text("AXRole").as_deref() == Some("AXWindow") {
        return Some(e);
    }
    e.element("AXWindow").or_else(|| e.element("AXTopLevelUIElement"))
}

pub fn minimize_at(p: Point) -> bool {
    window_at(p).is_some_and(|w| w.set_flag("AXMinimized", true))
}

/// Fills the usable area of the screen, given by the caller. Doing it again brings the old size back from
/// `before`, because macOS keeps no record of it.
pub fn maximize_at(p: Point, area: Rect, before: &mut HashMap<u32, Rect>) -> bool {
    let Some(w) = window_at(p) else { return false };
    if w.flag("AXFullScreen") == Some(true) {
        return false;
    }
    let near = |a: f64, b: f64| (a - b).abs() < 2.0;
    let (id, now) = (w.window_id(), w.frame());
    // Terminals, for example, only take sizes that fit their rows, so the size may be a bit smaller.
    let full = now.is_some_and(|f| {
        near(f.x, area.x) && near(f.y, area.y) && area.w - f.w < 40.0 && area.h - f.h < 40.0
    });
    let area = match (full, id) {
        (true, Some(id)) => before.remove(&id).unwrap_or(area),
        (false, Some(id)) => {
            // Windows that are gone would collect here.
            if before.len() > 200 {
                before.clear();
            }
            before.extend(now.map(|f| (id, f)));
            area
        }
        _ => area,
    };
    // Apps that animate for screen readers would refuse the second step.
    const ENHANCED: &str = "AXEnhancedUserInterface";
    let app = crate::window::at(p).and_then(|w| Element::app(w.pid));
    let enhanced = app.as_ref().and_then(|a| a.flag(ENHANCED)) == Some(true);
    if enhanced && let Some(a) = &app {
        a.set_flag(ENHANCED, false);
    }
    w.set_frame(area);
    if enhanced && let Some(a) = &app {
        a.set_flag(ENHANCED, true);
    }
    w.frame().is_some_and(|f| near(f.x, area.x) && near(f.y, area.y))
}

/// Whether a click at this point would do something, such as opening a link.
pub fn is_pressable(p: Point) -> bool {
    const ROLES: [&str; 12] = [
        "AXLink",
        "AXButton",
        "AXMenuItem",
        "AXMenuBarItem",
        "AXCheckBox",
        "AXRadioButton",
        "AXPopUpButton",
        "AXTab",
        "AXDockItem",
        "AXMenuButton",
        "AXDisclosureTriangle",
        "AXIncrementor",
    ];
    let mut e = Element::at(p);
    // The text of a link is inside of the link.
    for _ in 0..5 {
        let Some(this) = e else { return false };
        let role = this.text("AXRole").unwrap_or_default();
        if ROLES.contains(&role.as_str()) {
            return true;
        }
        if matches!(role.as_str(), "AXWindow" | "AXWebArea" | "AXScrollArea" | "AXApplication") {
            return false;
        }
        if role != "AXStaticText" && role != "AXGroup" && this.actions().iter().any(|a| a == "AXPress") {
            return true;
        }
        e = this.element("AXParent");
    }
    false
}
