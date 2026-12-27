//! Windows, and the mark that shows where auto scroll started.

use super::layout::pin;
use super::{View, attach, mtm, ns};
use crate::guard::guard;
use mou_core::types::Point;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSBezierPath, NSBitmapImageRep,
    NSColor, NSScreen, NSView, NSWindow, NSWindowCollectionBehavior, NSWindowDelegate, NSWindowStyleMask,
    NSWindowTitleVisibility,
};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSEdgeInsets, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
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

struct Ivars {
    on_close: RefCell<Option<Rc<dyn Fn()>>>,
}

thread_local! {
    /// While a window is open, mou has a Dock icon and takes part in Command-Tab like other apps.
    static OPEN: Cell<usize> = const { Cell::new(0) };
}

fn count_open(by: isize) {
    let n = OPEN.get().saturating_add_signed(by);
    OPEN.set(n);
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
                count_open(-1);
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
    window: Retained<NSWindow>,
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
        // SAFETY: the values describe a normal window.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm()),
                rect,
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: the window is kept by this struct, so it must not free itself when it closes.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&ns(title));
        window.setContentMinSize(NSSize::new(size.0.min(620.0), size.1.min(420.0)));
        // Window restoration would only leave files behind.
        window.setRestorable(false);
        window.center();
        let d = Delegate::alloc(mtm()).set_ivars(Ivars { on_close: RefCell::new(None) });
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
        if !self.window.isVisible() {
            count_open(1);
        }
        self.window.makeKeyAndOrderFront(None::<&AnyObject>);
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

    pub fn is_visible(&self) -> bool {
        self.window.isVisible()
    }

    /// Moves to where another window is.
    pub fn take_place_of(&self, old: &Window) {
        self.window.setFrame_display(old.window.frame(), true);
    }

    /// Ends editing, so that a half-typed value is saved.
    pub fn finish_editing(&self) {
        self.window.makeFirstResponder(None);
    }

    /// Controls that VoiceOver cannot name, also in folded parts. Only for checking during development.
    pub fn unnamed(&self) -> Vec<String> {
        use objc2_app_kit::{NSAccessibility, NSControl, NSTextField, NSView};
        fn look(v: &NSView, out: &mut Vec<String>) {
            for v in v.subviews().iter() {
                if let Some(c) = v.downcast_ref::<NSControl>() {
                    // Plain text is its own name.
                    let text = c.downcast_ref::<NSTextField>().is_some_and(|t| !t.isEditable());
                    let name =
                        |s: Option<Retained<objc2_foundation::NSString>>| s.is_some_and(|s| !s.is_empty());
                    let scroller = c.downcast_ref::<objc2_app_kit::NSScroller>().is_some();
                    if !text && !scroller && !name(c.accessibilityLabel()) && !name(c.accessibilityTitle()) {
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

    /// Draws the content into a PNG file. Only for checking the interface during development.
    pub fn snapshot(&self, file: &std::path::Path, dark: bool) -> bool {
        // SAFETY: reads constants of the framework.
        let name = unsafe {
            if dark { objc2_app_kit::NSAppearanceNameDarkAqua } else { objc2_app_kit::NSAppearanceNameAqua }
        };
        let look = objc2_app_kit::NSAppearance::appearanceNamed(name);
        objc2_app_kit::NSAppearanceCustomization::setAppearance(&*self.window, look.as_deref());
        settle();
        snapshot(&self.window, file)
    }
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

/// Gives a new window time to appear and to finish its movements.
fn settle() {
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
