//! Windows, and the mark that shows where auto scroll started.

use super::layout::pin;
use super::menu::need_main_menu;
use super::{View, attach, mtm, ns};
use crate::guard::guard;
use mou_core::types::Point;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSBezierPath, NSBitmapImageRep,
    NSColor, NSMenuItem, NSScreen, NSTextView, NSView, NSWindow, NSWindowCollectionBehavior,
    NSWindowDelegate, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGImage;
use objc2_foundation::{
    NSEdgeInsets, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSUndoManager,
};
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

define_class!(
    // SAFETY: NSView may be subclassed, and the class does not implement Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouFlippedView"]
    struct Flipped;

    impl Flipped {
        // SAFETY: the signature is the one of NSView's method.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

/// A view whose content starts at the top, as scrolling content should.
pub(super) fn flipped() -> Retained<NSView> {
    // SAFETY: NSView's `init` has this signature.
    let v: Retained<Flipped> = unsafe { msg_send![Flipped::alloc(mtm()), init] };
    Retained::into_super(v)
}

/// A page of the main window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub id: &'static str,
    pub title: String,
    pub symbol: &'static str,
}

/// Where a window is and how large it is, in the coordinates of AppKit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Place {
    fn of(r: NSRect) -> Self {
        Self { x: r.origin.x, y: r.origin.y, width: r.size.width, height: r.size.height }
    }

    /// The same place, made small enough for its display. `None` if its title bar cannot be reached on any of them.
    fn on(self, displays: &[Self]) -> Option<Self> {
        const TITLE: f64 = 28.0;
        const ENOUGH: f64 = 120.0;
        let top = self.y + self.height;
        let overlap = |d: &Self| (self.x + self.width).min(d.x + d.width) - self.x.max(d.x);
        let d = displays
            .iter()
            .filter(|d| top <= d.y + d.height + 1.0 && top - TITLE >= d.y && overlap(d) >= ENOUGH)
            .max_by(|a, b| overlap(a).total_cmp(&overlap(b)))?;
        let (width, height) = (self.width.min(d.width), self.height.min(d.height));
        let y = (top - height).max(d.y);
        Some(Self { x: self.x, y, width, height })
    }
}

struct FrameIvars {
    /// Whether the last change can be undone, and how.
    undo: RefCell<Option<Undo>>,
}

type Undo = (Rc<dyn Fn() -> bool>, Rc<dyn Fn()>);

define_class!(
    // SAFETY: NSWindow may be subclassed, and the class does not implement Drop.
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouWindow"]
    #[ivars = FrameIvars]
    struct Frame;

    // SAFETY: the signatures are the ones of action methods and of NSMenuItemValidation.
    impl Frame {
        /// Pictures may show more than a display has room for.
        #[cfg(debug_assertions)]
        #[unsafe(method(constrainFrameRect:toScreen:))]
        fn constrain(&self, r: NSRect, s: Option<&NSScreen>) -> NSRect {
            if super::pretends("size") {
                return r;
            }
            // SAFETY: passes the call on with the same signature.
            unsafe { msg_send![super(self), constrainFrameRect: r, toScreen: s] }
        }

        /// Undoes what is being typed, and otherwise the last change of a setting.
        #[unsafe(method(undo:))]
        fn undo(&self, _: Option<&AnyObject>) {
            guard((), || {
                if let Some(typing) = self.typing().filter(|u| u.canUndo()) {
                    return typing.undo();
                }
                let own = self.ivars().undo.borrow().clone();
                if let Some((can, undo)) = own
                    && can()
                {
                    undo();
                }
            });
        }

        #[unsafe(method(redo:))]
        fn redo(&self, _: Option<&AnyObject>) {
            guard((), || {
                if let Some(typing) = self.typing().filter(|u| u.canRedo()) {
                    typing.redo();
                }
            });
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, i: &NSMenuItem) -> bool {
            guard(false, || {
                let typing = self.typing();
                match i.action() {
                    Some(a) if a == sel!(undo:) => {
                        let own = self.ivars().undo.borrow().clone();
                        typing.is_some_and(|u| u.canUndo()) || own.is_some_and(|(can, _)| can())
                    }
                    Some(a) if a == sel!(redo:) => typing.is_some_and(|u| u.canRedo()),
                    // SAFETY: passes the question on with the same signature.
                    _ => unsafe { msg_send![super(self), validateMenuItem: i] },
                }
            })
        }

        /// Pictures should look as if the window were in front, without taking the keyboard from the user.
        #[cfg(debug_assertions)]
        #[unsafe(method(isKeyWindow))]
        fn is_key(&self) -> bool {
            // SAFETY: passes the question on with the same signature.
            super::pretends("active") || unsafe { msg_send![super(self), isKeyWindow] }
        }

        #[cfg(debug_assertions)]
        #[unsafe(method(isMainWindow))]
        fn is_main(&self) -> bool {
            // SAFETY: passes the question on with the same signature.
            super::pretends("active") || unsafe { msg_send![super(self), isMainWindow] }
        }

        #[cfg(debug_assertions)]
        #[unsafe(method(hasKeyAppearance))]
        fn has_key(&self) -> bool {
            // SAFETY: passes the question on with the same signature.
            super::pretends("active") || unsafe { msg_send![super(self), hasKeyAppearance] }
        }

        #[cfg(debug_assertions)]
        #[unsafe(method(hasMainAppearance))]
        fn has_main(&self) -> bool {
            // SAFETY: passes the question on with the same signature.
            super::pretends("active") || unsafe { msg_send![super(self), hasMainAppearance] }
        }

        #[cfg(debug_assertions)]
        #[unsafe(method(_hasActiveControls))]
        fn has_active(&self) -> bool {
            // SAFETY: passes the question on with the same signature.
            super::pretends("active") || unsafe { msg_send![super(self), _hasActiveControls] }
        }

        #[cfg(debug_assertions)]
        #[unsafe(method(_hasActiveAppearance))]
        fn is_active(&self) -> bool {
            // SAFETY: passes the question on with the same signature.
            super::pretends("active") || unsafe { msg_send![super(self), _hasActiveAppearance] }
        }
    }
);

impl Frame {
    /// The undo manager of the text field that is being edited.
    fn typing(&self) -> Option<Retained<NSUndoManager>> {
        let t = self.firstResponder()?.downcast::<NSTextView>().ok()?;
        t.isEditable().then(|| t.undoManager())?
    }
}

struct Ivars {
    on_close: RefCell<Option<Rc<dyn Fn()>>>,
    /// From being shown until being closed, also while the window is in the Dock or mou is hidden.
    open: Cell<bool>,
}

thread_local! {
    /// While a window is open, mou has a Dock icon and takes part in Command-Tab like other apps.
    static OPEN: Cell<usize> = const { Cell::new(0) };
}

fn count_open(by: isize) {
    let n = OPEN.get().saturating_add_signed(by);
    OPEN.set(n);
    if n > 0 {
        need_main_menu();
    }
    let policy =
        if n > 0 { NSApplicationActivationPolicy::Regular } else { NSApplicationActivationPolicy::Accessory };
    NSApplication::sharedApplication(mtm()).setActivationPolicy(policy);
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouWindowDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    // SAFETY: NSObjectProtocol has no rules to follow.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the method has the signature of the protocol.
    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowWillClose:))]
        fn will_close(&self, _: &NSNotification) {
            guard((), || {
                if self.ivars().open.replace(false) {
                    count_open(-1);
                }
                let f = self.ivars().on_close.borrow().clone();
                if let Some(f) = f {
                    f();
                }
            });
        }
    }
);

#[derive(Clone)]
pub struct Window {
    window: Retained<Frame>,
    delegate: Retained<Delegate>,
}

impl Window {
    pub fn new(title: &str, size: (f64, f64), resizable: bool) -> Self {
        let mut style =
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable;
        if resizable {
            style |= NSWindowStyleMask::Resizable;
        }
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(size.0, size.1));
        let window = Frame::alloc(mtm()).set_ivars(FrameIvars { undo: RefCell::new(None) });
        let buffered = NSBackingStoreType::Buffered;
        // SAFETY: the values describe a normal window, and NSWindow's `init` has this signature.
        let window: Retained<Frame> = unsafe {
            msg_send![super(window), initWithContentRect: rect, styleMask: style, backing: buffered, defer: false]
        };
        // SAFETY: the window is kept by this struct, so it must not free itself when it closes.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&ns(title));
        window.setAutorecalculatesKeyViewLoop(true);
        // Window restoration would only leave files behind.
        window.setRestorable(false);
        window.center();
        let d =
            Delegate::alloc(mtm()).set_ivars(Ivars { on_close: RefCell::new(None), open: Cell::new(false) });
        // SAFETY: NSObject's `init` has this signature.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(d), init] };
        window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        attach(&window, &delegate);
        Self { window, delegate }
    }

    pub(super) fn raw(&self) -> &NSWindow {
        &self.window
    }

    pub fn on_close(&self, f: impl Fn() + 'static) {
        self.delegate.ivars().on_close.replace(Some(Rc::new(f)));
    }

    /// What ⌘Z does while no text is being typed: whether there is something to undo, and undoing it.
    pub fn on_undo(&self, can: impl Fn() -> bool + 'static, undo: impl Fn() + 'static) {
        self.window.ivars().undo.replace(Some((Rc::new(can), Rc::new(undo))));
    }

    /// Any size, for pictures.
    #[cfg(debug_assertions)]
    pub fn picture_size(&self, width: f64, height: f64) {
        self.window.setContentSize(NSSize::new(width, height));
        settle();
    }

    pub fn min_size(&self, width: f64, height: f64) {
        self.window.setContentMinSize(NSSize::new(width, height));
    }

    /// `None` while the window fills a display of its own.
    pub fn place(&self) -> Option<Place> {
        let full = self.window.styleMask().contains(NSWindowStyleMask::FullScreen);
        (!full).then(|| Place::of(self.window.frame()))
    }

    /// Goes back to an earlier place if a display is still there.
    pub fn put(&self, p: Place) {
        let displays: Vec<Place> =
            NSScreen::screens(mtm()).iter().map(|s| Place::of(s.visibleFrame())).collect();
        if let Some(p) = p.on(&displays) {
            let r = NSRect::new(NSPoint::new(p.x, p.y), NSSize::new(p.width, p.height));
            self.window.setFrame_display(r, true);
        }
    }

    /// The content reaches below the title bar, which shows no title.
    pub fn hide_title(&self) {
        self.window.setStyleMask(self.window.styleMask() | NSWindowStyleMask::FullSizeContentView);
        self.window.setTitlebarAppearsTransparent(true);
        self.window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        self.window.setMovableByWindowBackground(true);
    }

    pub fn set_content(&self, v: &View) {
        let root = NSView::new(mtm());
        pin(&root, &v.0, NSEdgeInsets { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0 }, true);
        self.window.setContentView(Some(&root));
    }

    pub fn show(&self) {
        if !self.delegate.ivars().open.replace(true) {
            count_open(1);
        }
        self.window.makeKeyAndOrderFront(None::<&AnyObject>);
        // While another app is in front, macOS would leave the window behind it until mou is active.
        self.window.orderFrontRegardless();
        NSApplication::sharedApplication(mtm()).activate();
    }

    /// Shows the window as a sheet of another one.
    pub fn show_in(&self, parent: &Window) {
        self.finish_editing();
        parent.window.beginSheet_completionHandler(&self.window, None);
    }

    pub fn close(&self) {
        if let Some(p) = self.window.sheetParent() {
            p.endSheet(&self.window);
            self.window.orderOut(None::<&AnyObject>);
            // A sheet does not tell its delegate that it closes.
            let f = self.delegate.ivars().on_close.borrow().clone();
            if let Some(f) = f {
                f();
            }
            return;
        }
        self.window.close();
    }

    /// Whether the user has not closed it. It can still be out of sight: in the Dock, or with all of mou hidden.
    pub fn is_open(&self) -> bool {
        self.delegate.ivars().open.get()
    }

    pub fn is_visible(&self) -> bool {
        self.window.isVisible()
    }

    /// Whether it is above all other windows of mou.
    #[cfg(debug_assertions)]
    pub fn is_first(&self) -> bool {
        let all = NSApplication::sharedApplication(mtm()).orderedWindows();
        all.iter().next().is_some_and(|w| w.windowNumber() == self.window.windowNumber())
    }

    /// Moves to where another window is, with the title bar at the same place.
    pub fn take_top_of(&self, old: &Window) {
        let (own, old) = (self.window.frame(), old.window.frame());
        let y = old.origin.y + old.size.height - own.size.height;
        self.window.setFrameOrigin(NSPoint::new(old.origin.x, y));
    }

    /// Makes the window as large as its content needs. Its title bar stays where it is.
    pub fn fit(&self) {
        if let Some(v) = self.window.contentView() {
            self.fit_to(v.fittingSize());
        }
    }

    pub(super) fn fit_to(&self, size: NSSize) {
        fit(&self.window, size);
    }

    /// Ends editing, so that a half-typed value is saved.
    pub fn finish_editing(&self) {
        self.window.makeFirstResponder(None);
    }

    /// Controls that VoiceOver cannot name, also in folded parts. Only for checking during development.
    pub fn unnamed(&self) -> Vec<String> {
        use objc2_app_kit::{NSAccessibility, NSControl, NSTextField, NSView};
        fn look(v: &NSView, out: &mut Vec<String>) {
            for v in v.subviews().iter().filter(|v| !v.isHidden()) {
                if let Some(c) = v.downcast_ref::<NSControl>() {
                    // Plain text is its own name.
                    let text = c.downcast_ref::<NSTextField>().is_some_and(|t| !t.isEditable());
                    let name =
                        |s: Option<Retained<objc2_foundation::NSString>>| s.is_some_and(|s| !s.is_empty());
                    let scroller = c.downcast_ref::<objc2_app_kit::NSScroller>().is_some();
                    // VoiceOver passes over pictures next to a text that says the same.
                    let silent = c
                        .downcast_ref::<objc2_app_kit::NSImageView>()
                        .is_some_and(|i| !i.isAccessibilityElement());
                    if !text
                        && !scroller
                        && !silent
                        && !name(c.accessibilityLabel())
                        && !name(c.accessibilityTitle())
                    {
                        out.push(format!("{} {:?}", c.class().name().to_string_lossy(), c.stringValue()));
                    }
                } else {
                    look(&v, out);
                }
            }
        }
        let mut out = Vec::new();
        if let Some(v) = self.window.contentView() {
            look(&v, &mut out);
        }
        out
    }

    /// The visible control with this name, for rehearsals.
    #[cfg(debug_assertions)]
    fn named(&self, name: &str) -> Option<Retained<objc2_app_kit::NSControl>> {
        use objc2_app_kit::{NSAccessibility, NSControl, NSView};
        fn look(v: &NSView, name: &str) -> Option<Retained<NSControl>> {
            v.subviews().iter().filter(|v| !v.isHidden()).find_map(|v| {
                let c = v.downcast_ref::<NSControl>();
                let same = |s: Option<Retained<objc2_foundation::NSString>>| {
                    s.is_some_and(|s| s.to_string() == name)
                };
                match c.filter(|c| same(c.accessibilityLabel()) || same(c.accessibilityTitle())) {
                    Some(c) => Some(c.into()),
                    None => look(&v, name),
                }
            })
        }
        let all = self.window.contentView()?;
        look(&all, name)
    }

    /// Clicks a control, as the user would.
    #[cfg(debug_assertions)]
    pub fn click(&self, name: &str) -> bool {
        let c = self.named(name);
        // SAFETY: a control accepts a click without a sender.
        c.is_some_and(|c| unsafe {
            c.performClick(None);
            true
        })
    }

    /// The pictures that are visible.
    #[cfg(debug_assertions)]
    pub fn pictures(&self) -> Vec<super::Canvas> {
        fn look(v: &objc2_app_kit::NSView, out: &mut Vec<super::Canvas>) {
            for v in v.subviews().iter().filter(|v| !v.isHidden()) {
                out.extend(super::canvas::picture_in(&v));
                look(&v, out);
            }
        }
        let mut out = Vec::new();
        if let Some(v) = self.window.contentView() {
            look(&v, &mut out);
        }
        out
    }

    /// Types into a field and leaves it.
    #[cfg(debug_assertions)]
    pub fn type_into(&self, name: &str, text: &str) -> bool {
        let Some(c) = self.named(name) else { return false };
        self.window.makeFirstResponder(Some(&c));
        let Some(e) = c.currentEditor() else { return false };
        // SAFETY: the editor is a text view, which accepts a string for the selected range.
        unsafe {
            e.selectAll(None);
            let () = msg_send![&e, insertText: &*ns(text)];
        }
        self.window.makeFirstResponder(None)
    }

    /// Chooses an entry of a menu button by the titles on the way to it. Returns all titles if it is not there.
    #[cfg(debug_assertions)]
    pub fn choose(&self, name: &str, path: &[&str]) -> Result<(), Vec<String>> {
        let b = self.named(name).and_then(|c| c.downcast::<objc2_app_kit::NSPopUpButton>().ok());
        let Some(mut menu) = b.and_then(|b| b.menu()) else { return Err(vec!["no such button".into()]) };
        if let Some(d) = menu.delegate() {
            // SAFETY: the delegate of these menus implements the optional method.
            unsafe {
                let () = msg_send![&*d, menuNeedsUpdate: &*menu];
            }
        }
        for (i, title) in path.iter().enumerate() {
            let at = menu.indexOfItemWithTitle(&ns(title));
            let titles = || menu.itemArray().iter().map(|i| i.title().to_string()).collect();
            let Some(item) = menu.itemAtIndex(at) else { return Err(titles()) };
            if i + 1 == path.len() {
                menu.performActionForItemAtIndex(at);
                return Ok(());
            }
            let Some(sub) = item.submenu() else { return Err(titles()) };
            menu = sub;
        }
        Err(vec![])
    }

    /// Opens the menu of a button and takes a picture of it.
    #[cfg(debug_assertions)]
    pub fn picture_of_menu(&self, name: &str, file: &std::path::Path, dark: bool) {
        let b = self.named(name).and_then(|c| c.downcast::<objc2_app_kit::NSPopUpButton>().ok());
        if let Some(menu) = b.and_then(|b| b.menu()) {
            picture_of_menu(&menu, file, dark);
        }
    }

    /// What Tab reaches, in this order: each control with what VoiceOver says, its value, and the key that presses it.
    #[cfg(debug_assertions)]
    pub fn key_order(&self) -> Vec<String> {
        use objc2_app_kit::{NSAccessibility, NSButton, NSControl, NSView};
        self.window.recalculateKeyViewLoop();
        let mut out = Vec::new();
        let mut seen: Vec<Retained<NSView>> = Vec::new();
        let mut next = self.window.contentView();
        while let Some(v) = next {
            if seen.contains(&v) {
                break;
            }
            // SAFETY: the key view loop only contains views of this window, which is alive.
            next = unsafe { v.nextKeyView() };
            let usable = v.acceptsFirstResponder() && !v.isHiddenOrHasHiddenAncestor();
            if let Some(c) = v.downcast_ref::<NSControl>().filter(|c| usable && c.isEnabled()) {
                let name = c.accessibilityLabel().or_else(|| c.accessibilityTitle());
                let name = name.map(|n| n.to_string()).unwrap_or_default();
                let value = c.accessibilityValueDescription().map(|v| v.to_string());
                let key = c.downcast_ref::<NSButton>().map(|b| b.keyEquivalent().to_string());
                let key = key.filter(|k| !k.is_empty()).map(|k| format!("  key {k:?}")).unwrap_or_default();
                let value = value.filter(|v| !v.is_empty()).unwrap_or_else(|| c.stringValue().to_string());
                out.push(format!("{}  “{name}”  = {value}{key}", c.class().name().to_string_lossy()));
            }
            seen.push(v);
        }
        out
    }

    /// Scrolls the page to its end, for pictures of the lower part.
    pub fn scroll_to_end(&self) {
        fn find(v: &objc2_app_kit::NSView, out: &mut Vec<Retained<objc2_app_kit::NSScrollView>>) {
            if v.isHiddenOrHasHiddenAncestor() {
                return;
            }
            if let Some(s) = v.downcast_ref::<objc2_app_kit::NSScrollView>() {
                out.push(s.into());
                return;
            }
            v.subviews().iter().for_each(|v| find(&v, out));
        }
        let mut all = Vec::new();
        if let Some(v) = self.window.contentView() {
            find(&v, &mut all);
        }
        if let Some(s) = all.iter().max_by(|a, b| a.frame().size.width.total_cmp(&b.frame().size.width))
            && let Some(doc) = s.documentView()
        {
            let end = doc.frame().size.height - s.contentView().bounds().size.height;
            doc.scrollPoint(objc2_foundation::NSPoint::new(0.0, end.max(0.0)));
        }
    }

    /// Changes the size of the content, for pictures of small and large windows.
    pub fn resize(&self, width: f64, height: f64) {
        self.window.setContentSize(NSSize::new(width, height));
        self.window.center();
    }

    /// Draws the content into a PNG file. Only for checking the interface during development.
    pub fn snapshot(&self, file: &std::path::Path, dark: bool) -> bool {
        use objc2_app_kit as kit;
        // SAFETY: reads constants of the framework.
        let name = unsafe {
            match (dark, super::strong_contrast()) {
                (false, false) => kit::NSAppearanceNameAqua,
                (true, false) => kit::NSAppearanceNameDarkAqua,
                (false, true) => kit::NSAppearanceNameAccessibilityHighContrastAqua,
                (true, true) => kit::NSAppearanceNameAccessibilityHighContrastDarkAqua,
            }
        };
        let look = objc2_app_kit::NSAppearance::appearanceNamed(name);
        objc2_app_kit::NSAppearanceCustomization::setAppearance(self.raw(), look.as_deref());
        settle();
        snapshot(&self.window, file)
    }
}

/// Gives a window a new size. Its title bar stays where it is.
pub(super) fn fit(w: &NSWindow, size: NSSize) {
    let old = w.frame();
    let new = w.frameRectForContentRect(NSRect::new(NSPoint::new(0.0, 0.0), size)).size;
    if (old.size.height - new.height).abs() < 0.5 && (old.size.width - new.width).abs() < 0.5 {
        return;
    }
    let y = old.origin.y + old.size.height - new.height;
    let to = NSRect::new(NSPoint::new(old.origin.x, y), NSSize::new(new.width, new.height));
    w.setFrame_display_animate(to, true, w.isVisible() && super::animation_allowed());
}

pub(super) fn snapshot(window: &NSWindow, file: &std::path::Path) -> bool {
    // Glass is only drawn on the screen, so a picture of the window on the screen comes first.
    if let Some(rep) = screen_picture(window.windowNumber()) {
        return write_png(&rep, file);
    }
    // The frame view includes the title bar and toolbar.
    let Some(v) = window.contentView() else { return false };
    // SAFETY: the superview is only used during this call.
    let v = unsafe { v.superview() }.unwrap_or(v);
    v.layoutSubtreeIfNeeded();
    let b = v.bounds();
    let Some(rep) = v.bitmapImageRepForCachingDisplayInRect(b) else { return false };
    v.cacheDisplayInRect_toBitmapImageRep(b, &rep);
    write_png(&rep, file)
}

/// Opens a menu, takes a picture of it, and closes it again.
#[cfg(debug_assertions)]
pub(super) fn picture_of_menu(menu: &objc2_app_kit::NSMenu, file: &std::path::Path, dark: bool) {
    use objc2_app_kit as kit;
    // SAFETY: reads constants of the framework.
    let name = unsafe { if dark { kit::NSAppearanceNameDarkAqua } else { kit::NSAppearanceNameAqua } };
    let look = kit::NSAppearance::appearanceNamed(name);
    kit::NSAppearanceCustomization::setAppearance(menu, look.as_deref());
    let (m, file) = (Retained::<kit::NSMenu>::from(menu), file.to_path_buf());
    let take = block2::RcBlock::new(move |_: NonNull<objc2_foundation::NSTimer>| {
        for w in &NSApplication::sharedApplication(mtm()).windows() {
            let class = w.class().name().to_string_lossy();
            if w.isVisible() && class.contains("Menu") {
                snapshot(&w, &file);
            }
        }
        m.cancelTrackingWithoutAnimation();
    });
    // SAFETY: the timer runs once on the main thread, where the block was made.
    unsafe {
        let t = objc2_foundation::NSTimer::timerWithTimeInterval_repeats_block(0.8, false, &take);
        objc2_foundation::NSRunLoop::mainRunLoop()
            .addTimer_forMode(&t, objc2_foundation::NSRunLoopCommonModes);
    }
    let at = objc2_foundation::NSPoint::new(400.0, 600.0);
    menu.popUpMenuPositioningItem_atLocation_inView(None, at, None);
}

/// Gives a new window time to appear and to finish its movements.
pub(super) fn settle() {
    use objc2_foundation::{NSDate, NSRunLoop};
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(1.2));
}

fn write_png(rep: &NSBitmapImageRep, file: &std::path::Path) -> bool {
    // SAFETY: an empty dictionary has no values of a wrong type.
    let data = unsafe {
        rep.representationUsingType_properties(
            objc2_app_kit::NSBitmapImageFileType::PNG,
            &objc2_foundation::NSDictionary::new(),
        )
    };
    data.is_some_and(|d| std::fs::write(file, d.to_vec()).is_ok())
}

/// The window as it is on the screen. An app may take pictures of its own windows without a permission.
fn screen_picture(number: isize) -> Option<Retained<NSBitmapImageRep>> {
    type Create = unsafe extern "C-unwind" fn(CGRect, u32, u32, u32) -> Option<NonNull<CGImage>>;
    // SAFETY: looks for a function by name. It is no longer in the SDK, but still in the system.
    let f = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"CGWindowListCreateImage".as_ptr()) };
    if f.is_null() {
        return None;
    }
    // SAFETY: the function has had this signature since macOS 10.5.
    let f = unsafe { std::mem::transmute::<*mut libc::c_void, Create>(f) };
    const ONLY_THIS_WINDOW: u32 = 1 << 3;
    const WITHOUT_SHADOW: u32 = 1;
    let null = CGRect::new(CGPoint::new(f64::INFINITY, f64::INFINITY), CGSize::new(0.0, 0.0));
    // SAFETY: the null rectangle means the bounds of the window. The caller owns the image.
    let image = unsafe {
        let i = f(null, ONLY_THIS_WINDOW, u32::try_from(number).ok()?, WITHOUT_SHADOW)?;
        CFRetained::from_raw(i)
    };
    Some(NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image))
}

define_class!(
    // SAFETY: NSView may be subclassed, and the class does not implement Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouMarkView"]
    struct MarkView;

    impl MarkView {
        // SAFETY: the signature is the one of NSView's method.
        #[unsafe(method(drawRect:))]
        fn draw(&self, _: NSRect) {
            guard((), || {
                let b = self.bounds();
                let ring = NSRect::new(NSPoint::new(2.0, 2.0), NSSize::new(b.size.width - 4.0, b.size.height - 4.0));
                let circle = NSBezierPath::bezierPathWithOvalInRect(ring);
                NSColor::windowBackgroundColor().colorWithAlphaComponent(0.85).setFill();
                circle.fill();
                NSColor::controlAccentColor().set();
                circle.setLineWidth(1.5);
                circle.stroke();
                let (cx, cy) = (b.size.width / 2.0, b.size.height / 2.0);
                for (dx, dy) in [(0.0, 1.0), (0.0, -1.0), (1.0, 0.0), (-1.0, 0.0)] {
                    let p = NSBezierPath::new();
                    let at = |along: f64, side: f64| {
                        NSPoint::new(cx + dx * along + dy * side, cy + dy * along + dx * side)
                    };
                    p.moveToPoint(at(10.0, 0.0));
                    p.lineToPoint(at(6.5, 3.0));
                    p.lineToPoint(at(6.5, -3.0));
                    p.closePath();
                    p.fill();
                }
            });
        }
    }
);

/// A small sign on top of everything that lets clicks through.
pub struct Mark {
    window: Retained<NSWindow>,
}

const MARK_SIZE: f64 = 30.0;

impl Default for Mark {
    fn default() -> Self {
        Self::new()
    }
}

impl Mark {
    pub fn new() -> Self {
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(MARK_SIZE, MARK_SIZE));
        // SAFETY: the values describe a normal window without a frame.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm()),
                rect,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                true,
            )
        };
        // SAFETY: the window is kept by this struct, so it must not free itself when it closes.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setIgnoresMouseEvents(true);
        window.setLevel(objc2_app_kit::NSScreenSaverWindowLevel);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        // SAFETY: NSView's `init` has this signature.
        let v: Retained<MarkView> = unsafe { msg_send![MarkView::alloc(mtm()), init] };
        window.setContentView(Some(&v));
        Self { window }
    }

    /// Shows the mark at a point in event coordinates, or hides it.
    pub fn show(&self, at: Option<Point>) {
        let Some(p) = at else { return self.window.orderOut(None::<&AnyObject>) };
        let height = NSScreen::screens(mtm()).firstObject().map_or(0.0, |s| s.frame().size.height);
        self.window.setFrameOrigin(NSPoint::new(p.x - MARK_SIZE / 2.0, height - p.y - MARK_SIZE / 2.0));
        self.window.orderFrontRegardless();
    }
}

#[cfg(test)]
mod tests {
    use super::Place;

    const fn place(x: f64, y: f64, width: f64, height: f64) -> Place {
        Place { x, y, width, height }
    }

    #[test]
    fn a_window_only_returns_to_where_it_can_be_reached() {
        let displays = [place(0.0, 0.0, 1440.0, 870.0), place(1440.0, 0.0, 1920.0, 1055.0)];
        let there = place(1600.0, 100.0, 900.0, 700.0);
        assert_eq!(there.on(&displays), Some(there));
        assert_eq!(there.on(&displays[..1]), None, "its display is gone");
        assert_eq!(place(-850.0, 100.0, 900.0, 700.0).on(&displays), None, "only a corner would be visible");
        assert_eq!(
            place(100.0, 600.0, 900.0, 700.0).on(&displays),
            None,
            "the title bar is above the display"
        );
        // Too large for the smaller display: the title bar stays where it was.
        assert_eq!(
            place(0.0, -130.0, 1800.0, 1000.0).on(&displays[..1]),
            Some(place(0.0, 0.0, 1440.0, 870.0))
        );
    }
}
