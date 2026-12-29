//! A small set of native controls with Rust closures instead of targets and selectors. The interface itself
//! is built from these in the `mou` crate, without any `unsafe`.
//!
//! Everything here lives on the main thread; the types cannot leave it.

mod app;
mod canvas;
mod controls;
mod dialog;
mod layout;
mod menu;
mod panel;
mod shell;
mod table;
mod tabs;
mod window;

pub use app::{
    Event, activate, animation_allowed, macos_language, on_main, open_url, opened_at_login, quit, reveal,
    run, strong_contrast, system_language,
};
pub use canvas::{Canvas, Ink, Painter, Shape, Touch, Type};
pub use controls::{
    Button, Checkbox, Disclosure, Label, Popup, Recorder, Segments, Slider, Spinner, Style, Switch, Symbol,
    TextArea, TextField, Tokens, app_icon, mark, pretty, use_icon,
};
#[cfg(debug_assertions)]
pub use dialog::picture_next;
pub use dialog::{Answer, Facts, Offer, alert, choose_any, choose_file, choose_save, copy_text};
pub use layout::{
    Align, Holder, card, centered, column, empty, equal_row, group, line, line_from, live_line, padded, row,
    scroller, section, section_with, sections, spacer, warning, wide,
};
#[cfg(debug_assertions)]
pub use menu::main_menu_titles;
pub use menu::{Item, Menu, MenuButton, Standard, open_menu, set_main_menu};
pub use panel::StatusMenu;
pub use shell::{Shell, Tool, ToolKind};
pub use table::{List, Row, Sign};
pub use tabs::Tabs;
pub use window::{Mark, Place, Tab, Window};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSAccessibility, NSAnimationContext, NSControl, NSView};
use objc2_foundation::{NSObjectProtocol, NSString};

use crate::guard::guard;

/// The main thread. Panics elsewhere, which cannot happen: all public types here are bound to it.
pub(crate) fn mtm() -> MainThreadMarker {
    MainThreadMarker::new().expect("the interface runs on the main thread")
}

/// Lets pictures show what only the user may switch on for the whole Mac: `active`, `still`, `strong`.
#[cfg(debug_assertions)]
pub(crate) fn pretends(what: &str) -> bool {
    std::env::var("MOU_PRETEND").is_ok_and(|v| v.split(',').any(|x| x == what))
}

#[cfg(not(debug_assertions))]
pub(crate) const fn pretends(_: &str) -> bool {
    false
}

thread_local! {
    static AT_ONCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Views that `f` shows, hides, or changes do so without a movement. For content that has just appeared as a whole.
pub fn at_once<T>(f: impl FnOnce() -> T) -> T {
    struct Before(bool);
    impl Drop for Before {
        fn drop(&mut self) {
            AT_ONCE.set(self.0);
        }
    }
    let _before = Before(AT_ONCE.replace(true));
    f()
}

/// Whether a change of a single view is shown as a movement.
pub(crate) fn changes_move() -> bool {
    !AT_ONCE.get() && animation_allowed()
}

/// Anything that can be placed in a window.
#[derive(Clone)]
pub struct View(pub(crate) Retained<NSView>);

impl View {
    pub fn is_hidden(&self) -> bool {
        self.0.isHidden()
    }

    /// Shows or hides the view. In an open window, the views around it make room with a short movement.
    pub fn set_hidden(&self, hidden: bool) {
        if self.0.isHidden() == hidden {
            return;
        }
        let window = self.0.window().filter(|w| w.isVisible() && changes_move());
        let Some(root) = window.and_then(|w| w.contentView()) else { return self.0.setHidden(hidden) };
        let v = self.0.clone();
        let changes = block2::RcBlock::new(move |c: std::ptr::NonNull<NSAnimationContext>| {
            // SAFETY: AppKit passes a valid context.
            let c = unsafe { c.as_ref() };
            c.setDuration(0.22);
            c.setAllowsImplicitAnimation(true);
            v.setHidden(hidden);
            root.layoutSubtreeIfNeeded();
        });
        NSAnimationContext::runAnimationGroup(&changes);
    }

    /// Whether it is as large as the view around it, once everything is laid out.
    #[cfg(debug_assertions)]
    pub fn fills_its_place(&self) -> bool {
        // SAFETY: the superview is only used during this call.
        let Some(outer) = (unsafe { self.0.superview() }) else { return false };
        outer.layoutSubtreeIfNeeded();
        !self.0.isHidden() && self.0.frame() == outer.bounds()
    }

    /// New content fades in, so that the eye notices the change.
    pub(crate) fn appear(&self) {
        use objc2_quartz_core::{CABasicAnimation, CAMediaTiming, CAPropertyAnimation};
        if !animation_allowed() {
            return;
        }
        self.0.setWantsLayer(true);
        let Some(layer) = self.0.layer() else { return };
        let a = CABasicAnimation::animationWithKeyPath(Some(&ns("opacity")));
        let _: &CAPropertyAnimation = &a;
        // SAFETY: numbers are valid values for this key.
        unsafe {
            a.setFromValue(Some(&objc2_foundation::NSNumber::new_f64(0.0)));
            a.setToValue(Some(&objc2_foundation::NSNumber::new_f64(1.0)));
        }
        a.setDuration(0.2);
        layer.addAnimation_forKey(&a, Some(&ns("appear")));
    }

    /// Switches all controls inside on or off. Lists stay on, because they only choose what is shown.
    pub fn set_all_enabled(&self, on: bool) {
        fn walk(v: &NSView, on: bool) {
            use objc2_app_kit::{NSScroller, NSTableView, NSTextField};
            if v.downcast_ref::<NSTableView>().is_some() || v.downcast_ref::<NSScroller>().is_some() {
                return;
            }
            let label = v.downcast_ref::<NSTextField>().is_some_and(|f| !f.isEditable());
            if let Some(c) = v.downcast_ref::<NSControl>().filter(|_| !label) {
                c.setEnabled(on);
            }
            v.subviews().iter().for_each(|s| walk(&s, on));
        }
        walk(&self.0, on);
    }

    /// What VoiceOver says for it.
    #[must_use]
    pub fn described(self, text: &str) -> Self {
        self.0.setAccessibilityLabel(Some(&NSString::from_str(text)));
        self
    }

    /// Shown when the pointer rests on it, and read by VoiceOver as help.
    #[must_use]
    pub fn tip(self, text: &str) -> Self {
        self.0.setToolTip(Some(&NSString::from_str(text)));
        self
    }

    /// Both views have to be in the same window or column already.
    pub fn as_wide_as(&self, other: &Self) {
        self.0.widthAnchor().constraintEqualToAnchor(&other.0.widthAnchor()).setActive(true);
    }

    #[must_use]
    pub fn width(self, w: f64) -> Self {
        self.0.widthAnchor().constraintEqualToConstant(w).setActive(true);
        self
    }

    #[must_use]
    pub fn max_width(self, w: f64) -> Self {
        self.0.widthAnchor().constraintLessThanOrEqualToConstant(w).setActive(true);
        self
    }

    #[must_use]
    pub fn min_width(self, w: f64) -> Self {
        self.0.widthAnchor().constraintGreaterThanOrEqualToConstant(w).setActive(true);
        self
    }

    #[must_use]
    pub fn height(self, h: f64) -> Self {
        self.0.heightAnchor().constraintEqualToConstant(h).setActive(true);
        self
    }

    #[must_use]
    pub fn min_height(self, h: f64) -> Self {
        self.0.heightAnchor().constraintGreaterThanOrEqualToConstant(h).setActive(true);
        self
    }
}

type Callback = Box<dyn Fn()>;

pub(crate) struct TargetIvars {
    callback: Callback,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouTarget"]
    #[ivars = TargetIvars]
    pub(crate) struct Target;

    // SAFETY: NSObjectProtocol has no rules to follow.
    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        // SAFETY: the signature is the one of an action method.
        #[unsafe(method(fire:))]
        fn fire(&self, _sender: Option<&AnyObject>) {
            guard((), || (self.ivars().callback)());
        }
    }
);

impl Target {
    pub(crate) fn new(callback: impl Fn() + 'static) -> Retained<Self> {
        let t = Self::alloc(mtm()).set_ivars(TargetIvars { callback: Box::new(callback) });
        // SAFETY: NSObject's `init` has this signature.
        unsafe { msg_send![super(t), init] }
    }
}

/// Keeps `value` alive as long as `owner` lives.
pub(crate) fn attach(owner: &AnyObject, value: &AnyObject) {
    // Every object that gets attached needs a key of its own, and its address is one.
    let key = std::ptr::from_ref(value).cast();
    // SAFETY: both objects are valid, and the policy makes the owner retain the value.
    unsafe {
        objc2::ffi::objc_setAssociatedObject(
            std::ptr::from_ref(owner).cast_mut(),
            key,
            std::ptr::from_ref(value).cast_mut(),
            objc2::ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
        );
    }
}

/// Reports a text that is still being typed. A button does not take the keyboard away from a text field, so without this the
/// text would arrive only after whatever the button does, when it may belong to something else. This can show all values anew,
/// so a control that calls it has to read its own value before and set it again after.
pub(crate) fn commit_typing(w: Option<Retained<objc2_app_kit::NSWindow>>) {
    let Some(w) = w else { return };
    let typing = w
        .firstResponder()
        .and_then(|r| r.downcast::<objc2_app_kit::NSTextView>().ok())
        .is_some_and(|t| t.isFieldEditor());
    if typing {
        w.makeFirstResponder(None);
    }
}

/// Calls the closure when the user operates the control.
pub(crate) fn on_action(control: &NSControl, callback: impl Fn() + 'static) {
    let t = Target::new(callback);
    // SAFETY: the target implements the selector, and `attach` keeps it alive.
    unsafe {
        control.setTarget(Some(&t));
        control.setAction(Some(sel!(fire:)));
    }
    attach(control, &t);
}

pub(crate) fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}
