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
mod shell;
mod table;
mod window;

pub use app::{
    App, Event, animation_allowed, macos_language, on_main, open_url, quit, reveal, run, system_language,
    translate_menu,
};
pub use canvas::{Canvas, Ink, Painter, Shape, Touch, Type};
pub use controls::{
    Button, Checkbox, Label, Popup, Recorder, Segments, Slider, Style, Switch, Symbol, TextArea, TextField,
    Tile, app_icon, disclosure, image, pretty,
};
pub use dialog::{Answer, alert, choose_any, choose_file, choose_save, copy_text};
pub use layout::{
    Align, Holder, card, column, equal_row, line, live_line, padded, row, scroller, section, sections,
    spacer, wide,
};
pub use menu::{Item, StatusMenu, close_menu, open_menu};
pub use shell::{Shell, Tool, ToolKind, badge};
pub use table::{List, Row};
pub use window::{Mark, Tab, Window};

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

/// Anything that can be placed in a window.
#[derive(Clone)]
pub struct View(pub(crate) Retained<NSView>);

impl View {
    /// Shows or hides the view. In an open window, the views around it make room with a short movement.
    pub fn set_hidden(&self, hidden: bool) {
        if self.0.isHidden() == hidden {
            return;
        }
        let window = self.0.window().filter(|w| w.isVisible() && animation_allowed());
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
