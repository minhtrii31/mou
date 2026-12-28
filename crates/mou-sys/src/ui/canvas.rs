//! A view that draws a picture with a closure, can move it for a while, and reports the pointer.

use super::{Style, View, animation_allowed, mtm, ns, strong_contrast};
use crate::guard::guard;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAttributedStringNSStringDrawing, NSBezierPath, NSColor, NSColorSpace, NSEvent,
    NSFontAttributeName, NSForegroundColorAttributeName, NSGraphicsContext, NSImage, NSLineCapStyle,
    NSLineJoinStyle, NSTrackingArea, NSTrackingAreaOptions, NSView,
};
use objc2_core_graphics::CGContext;
use objc2_foundation::{
    NSAffineTransform, NSAttributedString, NSDictionary, NSEdgeInsets, NSObjectProtocol, NSPoint, NSRect,
    NSSize,
};
use objc2_quartz_core::{CACurrentMediaTime, CADisplayLink};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A color of the system. All of them follow light and dark mode, the accent color, and the contrast settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Text,
    Secondary,
    Tertiary,
    Separator,
    /// The ground of a card.
    Card,
    /// Behind text and lists.
    Background,
    /// The accent color of the user.
    Accent,
    /// Something needs attention.
    Warning,
    /// The knob of a switch, white in light and dark mode.
    Knob,
}

impl Ink {
    pub(super) fn color(self) -> Retained<NSColor> {
        match self {
            Self::Text => NSColor::labelColor(),
            Self::Secondary => NSColor::secondaryLabelColor(),
            Self::Tertiary => NSColor::tertiaryLabelColor(),
            Self::Separator => NSColor::separatorColor(),
            Self::Card => NSColor::quaternarySystemFillColor(),
            Self::Background => NSColor::textBackgroundColor(),
            Self::Accent if super::pretends("purple") => NSColor::systemPurpleColor(),
            Self::Accent => NSColor::controlAccentColor(),
            Self::Warning => NSColor::systemOrangeColor(),
            Self::Knob => NSColor::whiteColor(),
        }
    }
}

/// An outline. Coordinates start at the upper left.
#[derive(Clone)]
pub struct Shape(Retained<NSBezierPath>);

impl Default for Shape {
    fn default() -> Self {
        Self::new()
    }
}

impl Shape {
    pub fn new() -> Self {
        let p = NSBezierPath::new();
        p.setLineCapStyle(NSLineCapStyle::Round);
        p.setLineJoinStyle(NSLineJoinStyle::Round);
        Self(p)
    }

    pub fn rect(x: f64, y: f64, w: f64, h: f64, radius: f64) -> Self {
        let r = NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
        let radius = radius.min(w / 2.0).min(h / 2.0);
        Self(NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, radius, radius))
    }

    pub fn circle(x: f64, y: f64, radius: f64) -> Self {
        Self::rect(x - radius, y - radius, radius * 2.0, radius * 2.0, radius)
    }

    pub fn polyline(points: impl IntoIterator<Item = (f64, f64)>) -> Self {
        let mut s = Self::new();
        for (i, (x, y)) in points.into_iter().enumerate() {
            s = if i == 0 { s.from(x, y) } else { s.line(x, y) };
        }
        s
    }

    #[must_use]
    pub fn from(self, x: f64, y: f64) -> Self {
        self.0.moveToPoint(NSPoint::new(x, y));
        self
    }

    #[must_use]
    pub fn line(self, x: f64, y: f64) -> Self {
        self.0.lineToPoint(NSPoint::new(x, y));
        self
    }

    /// A curve to `end` with two control points.
    #[must_use]
    pub fn curve(self, a: (f64, f64), b: (f64, f64), end: (f64, f64)) -> Self {
        self.0.curveToPoint_controlPoint1_controlPoint2(
            NSPoint::new(end.0, end.1),
            NSPoint::new(a.0, a.1),
            NSPoint::new(b.0, b.1),
        );
        self
    }

    /// Both outlines as one, which is faster to draw than many.
    #[must_use]
    pub fn and(self, other: &Self) -> Self {
        self.0.appendBezierPath(&other.0);
        self
    }

    #[must_use]
    pub fn close(self) -> Self {
        self.0.closePath();
        self
    }
}

/// How a text is set.
#[derive(Clone, Copy, Debug)]
pub struct Type {
    pub style: Style,
    pub ink: Ink,
    /// 0 starts at the point, 0.5 is centered on it, 1 ends there.
    pub anchor: f64,
}

impl Type {
    pub const fn small(ink: Ink) -> Self {
        Self { style: Style::Note, ink, anchor: 0.0 }
    }

    #[must_use]
    pub const fn anchored(self, anchor: f64) -> Self {
        Self { anchor, ..self }
    }
}

/// A system color can already be partly transparent, so its opacity is multiplied and not replaced.
fn faded(ink: Ink, share: f64) -> Retained<NSColor> {
    let c = ink.color();
    if share >= 1.0 {
        return c;
    }
    c.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())
        .map_or(c, |c| c.colorWithAlphaComponent(c.alphaComponent() * share.max(0.0)))
}

/// Draws one frame.
pub struct Painter {
    pub width: f64,
    pub height: f64,
    /// The user wants more contrast.
    pub strong: bool,
    /// Seconds since the movement started. Without a movement it is infinite: the picture shows the end.
    pub time: f64,
}

impl Painter {
    pub fn fill(&self, s: &Shape, ink: Ink) {
        self.fill_faded(s, ink, 1.0);
    }

    /// `share` is how much of the color's own opacity is left.
    pub fn fill_faded(&self, s: &Shape, ink: Ink, share: f64) {
        faded(ink, share).setFill();
        s.0.fill();
    }

    pub fn stroke(&self, s: &Shape, ink: Ink, width: f64) {
        self.stroke_faded(s, ink, width, 1.0);
    }

    pub fn stroke_faded(&self, s: &Shape, ink: Ink, width: f64, share: f64) {
        faded(ink, share).setStroke();
        s.0.setLineWidth(width);
        s.0.stroke();
    }

    /// Circles in one color, each with its middle, its radius, and how much of the color is left.
    pub fn dots(&self, ink: Ink, all: impl IntoIterator<Item = (f64, f64, f64, f64)>) {
        // Changing the opacity of the canvas is much faster than looking up the color again for each.
        faded(ink, 1.0).setFill();
        for (x, y, radius, share) in all {
            Self::through(share, || Shape::circle(x, y, radius).0.fill());
        }
    }

    /// Everything drawn by `f` is this visible: 0 not at all, 1 as usual.
    pub fn faint(&self, share: f64, f: impl FnOnce()) {
        if share > 0.001 {
            Self::through(share, f);
        }
    }

    fn through(share: f64, f: impl FnOnce()) {
        Self::saved(|| {
            if let Some(c) = NSGraphicsContext::currentContext() {
                CGContext::set_alpha(Some(&c.CGContext()), share.clamp(0.0, 1.0));
            }
            f();
        });
    }

    /// Everything drawn by `f` stays inside of the shape.
    pub fn clipped(&self, s: &Shape, f: impl FnOnce()) {
        Self::saved(|| {
            s.0.addClip();
            f();
        });
    }

    /// Moves the origin to a point and scales what `f` draws.
    pub fn placed(&self, x: f64, y: f64, scale: f64, f: impl FnOnce()) {
        Self::saved(|| {
            let t = NSAffineTransform::new();
            t.translateXBy_yBy(x, y);
            t.scaleBy(scale);
            // SAFETY: an AppKit category adds `concat` to NSAffineTransform; it takes and returns nothing.
            let () = unsafe { msg_send![&*t, concat] };
            f();
        });
    }

    fn saved(f: impl FnOnce()) {
        NSGraphicsContext::saveGraphicsState_class();
        f();
        NSGraphicsContext::restoreGraphicsState_class();
    }

    fn string(text: &str, t: Type) -> Retained<NSAttributedString> {
        let font = super::controls::font(t.style);
        let color = t.ink.color();
        // SAFETY: reads constants of the framework.
        let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
        let values: [&AnyObject; 2] = [&font, &color];
        let d = NSDictionary::from_slices(&keys, &values);
        // SAFETY: each key has a value of its type.
        unsafe {
            NSAttributedString::initWithString_attributes(NSAttributedString::alloc(), &ns(text), Some(&d))
        }
    }

    /// Writes one line whose top is at `y`.
    pub fn text(&self, text: &str, x: f64, y: f64, t: Type) {
        let s = Self::string(text, t);
        let w = s.size().width;
        s.drawAtPoint(NSPoint::new(x - w * t.anchor, y));
    }

    /// How wide and how high a line is.
    pub fn text_size(&self, text: &str, t: Type) -> (f64, f64) {
        let s = Self::string(text, t).size();
        (s.width, s.height)
    }
}

/// A small picture for a menu or a button.
pub(super) fn picture(width: f64, height: f64, draw: impl Fn(&Painter) + 'static) -> Retained<NSImage> {
    let draw = block2::RcBlock::new(move |_: NSRect| -> objc2::runtime::Bool {
        guard((), || {
            draw(&Painter { width, height, strong: strong_contrast(), time: f64::INFINITY });
        });
        objc2::runtime::Bool::YES
    });
    NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(width, height), true, &draw)
}

/// What the pointer does above the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    /// Where, and when on the clock of [`Canvas::now`]. The program can be late, so its own clock would be uneven.
    Move {
        x: f64,
        y: f64,
        at: f64,
    },
    Leave,
    /// Points to the right and down. `notched` is a wheel without finer steps.
    Scroll {
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
        notched: bool,
    },
    /// A mouse button, counted from 0.
    Button(u32, bool),
}

type Draw = Box<dyn Fn(&Painter)>;
/// Says whether the picture used the event. Otherwise it goes on to the views behind.
type OnTouch = Rc<dyn Fn(&Canvas, Touch) -> bool>;

struct Ivars {
    draw: Draw,
    on_touch: RefCell<Option<OnTouch>>,
    link: RefCell<Option<Retained<CADisplayLink>>>,
    started: Cell<f64>,
    until: Cell<f64>,
    height: Cell<f64>,
    /// Only for a picture on top of another: asked before each frame whether the one below has changed, too.
    below: Option<Box<dyn Fn() -> bool>>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and the class does not implement Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouCanvas"]
    #[ivars = Ivars]
    struct Inner;

    // SAFETY: NSObjectProtocol has no rules to follow.
    unsafe impl NSObjectProtocol for Inner {}

    // SAFETY: the signatures are the ones of NSView and NSResponder, and of a display link's action.
    impl Inner {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        /// What VoiceOver does with a control: the same as a click.
        #[unsafe(method(accessibilityPerformPress))]
        fn press(&self) -> bool {
            let used = self.touch(Touch::Button(0, true));
            self.touch(Touch::Button(0, false));
            used
        }

        #[unsafe(method(intrinsicContentSize))]
        fn intrinsic(&self) -> NSSize {
            NSSize::new(-1.0, self.ivars().height.get())
        }

        #[unsafe(method(drawRect:))]
        fn draw(&self, _: NSRect) {
            guard((), || {
                let i = self.ivars();
                let time = if i.link.borrow().is_some() {
                    (CACurrentMediaTime() - i.started.get()).max(0.0)
                } else {
                    f64::INFINITY
                };
                let size = self.bounds().size;
                let p = Painter { width: size.width, height: size.height, strong: strong_contrast(), time };
                (i.draw)(&p);
            });
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn appearance_changed(&self) {
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn moved(&self) {
            if self.window().is_none() {
                self.stop();
            } else {
                // A movement may have been cut off when the page went away.
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(viewDidHide))]
        fn hid(&self) {
            // SAFETY: passes the call on with the signature of NSView's method.
            let () = unsafe { msg_send![super(self), viewDidHide] };
            self.stop();
        }

        #[unsafe(method(viewDidUnhide))]
        fn unhid(&self) {
            // SAFETY: passes the call on with the signature of NSView's method.
            let () = unsafe { msg_send![super(self), viewDidUnhide] };
            // A movement may have been cut off.
            self.setNeedsDisplay(true);
        }

        #[unsafe(method_id(hitTest:))]
        fn hit(&self, at: NSPoint) -> Option<Retained<NSView>> {
            // The pointer goes through to the picture below.
            if self.ivars().below.is_some() {
                None
            } else {
                // SAFETY: passes the call on with the signature of NSView's method.
                unsafe { msg_send![super(self), hitTest: at] }
            }
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking(&self) {
            guard((), || {
                for a in &self.trackingAreas() {
                    self.removeTrackingArea(&a);
                }
                if self.ivars().below.is_some() {
                    return;
                }
                let options = NSTrackingAreaOptions::MouseEnteredAndExited
                    | NSTrackingAreaOptions::MouseMoved
                    | NSTrackingAreaOptions::ActiveInKeyWindow
                    | NSTrackingAreaOptions::InVisibleRect;
                // SAFETY: the owner is this view, which outlives its tracking areas.
                let a = unsafe {
                    NSTrackingArea::initWithRect_options_owner_userInfo(
                        NSTrackingArea::alloc(),
                        self.bounds(),
                        options,
                        Some(self),
                        None,
                    )
                };
                self.addTrackingArea(&a);
            });
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, e: &NSEvent) {
            self.pointer(e);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) {
            self.pointer(e);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _: &NSEvent) {
            self.touch(Touch::Leave);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _: &NSEvent) {
            self.touch(Touch::Button(0, true));
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _: &NSEvent) {
            self.touch(Touch::Button(0, false));
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_down(&self, _: &NSEvent) {
            self.touch(Touch::Button(1, true));
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_up(&self, _: &NSEvent) {
            self.touch(Touch::Button(1, false));
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_down(&self, e: &NSEvent) {
            self.touch(Touch::Button(e.buttonNumber().max(0) as u32, true));
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_up(&self, e: &NSEvent) {
            self.touch(Touch::Button(e.buttonNumber().max(0) as u32, false));
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, e: &NSEvent) {
            let at = self.convertPoint_fromView(e.locationInWindow(), None);
            let used = self.touch(Touch::Scroll {
                x: at.x,
                y: at.y,
                dx: e.scrollingDeltaX(),
                dy: e.scrollingDeltaY(),
                notched: !e.hasPreciseScrollingDeltas(),
            });
            if !used {
                // SAFETY: passes the event on with the signature of NSResponder's method.
                let () = unsafe { msg_send![super(self), scrollWheel: e] };
            }
        }

        #[unsafe(method(tick:))]
        fn tick(&self, _: &CADisplayLink) {
            if CACurrentMediaTime() >= self.ivars().until.get() {
                self.stop();
            }
            self.setNeedsDisplay(true);
            guard((), || {
                let changed = self.ivars().below.as_ref().is_some_and(|f| f());
                // SAFETY: the view below is only used during this call.
                if let Some(v) = unsafe { self.superview() }.filter(|_| changed) {
                    v.setNeedsDisplay(true);
                }
            });
        }
    }
);

impl Inner {
    fn touch(&self, t: Touch) -> bool {
        guard(false, || {
            let f = self.ivars().on_touch.borrow().clone();
            f.is_some_and(|f| f(&Canvas(self.retain()), t))
        })
    }

    fn pointer(&self, e: &NSEvent) {
        let p = self.convertPoint_fromView(e.locationInWindow(), None);
        self.touch(Touch::Move { x: p.x, y: p.y, at: e.timestamp().min(CACurrentMediaTime()) });
    }

    fn stop(&self) {
        // The link keeps this view alive until then.
        if let Some(l) = self.ivars().link.take() {
            l.invalidate();
        }
    }
}

/// The picture that a view is, if it is one.
#[cfg(debug_assertions)]
pub(super) fn picture_in(v: &NSView) -> Option<Canvas> {
    v.downcast_ref::<Inner>().map(|c| Canvas(c.retain()))
}

#[derive(Clone)]
pub struct Canvas(Retained<Inner>);

impl Canvas {
    /// `name` is what VoiceOver says for the picture.
    pub fn new(name: &str, height: f64, draw: impl Fn(&Painter) + 'static) -> Self {
        Self::make(name, height, Box::new(draw), None)
    }

    /// A picture on top of this one, as large as it, for what moves. So the rest is not drawn again with each frame.
    /// Before each frame, `changed` says whether this picture has to be drawn anew as well.
    #[must_use]
    pub fn moving(&self, draw: impl Fn(&Painter) + 'static, changed: impl Fn() -> bool + 'static) -> Self {
        let top = Self::make("", self.0.ivars().height.get(), Box::new(draw), Some(Box::new(changed)));
        let none = NSEdgeInsets { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0 };
        super::layout::pin(&self.0, &top.0, none, true);
        top
    }

    fn make(name: &str, height: f64, draw: Draw, below: Option<Box<dyn Fn() -> bool>>) -> Self {
        let v = Inner::alloc(mtm()).set_ivars(Ivars {
            draw,
            on_touch: RefCell::new(None),
            link: RefCell::new(None),
            started: Cell::new(0.0),
            until: Cell::new(0.0),
            height: Cell::new(height),
            below,
        });
        // SAFETY: NSView's `init` has this signature.
        let v: Retained<Inner> = unsafe { msg_send![super(v), init] };
        v.setClipsToBounds(true);
        v.setAccessibilityElement(!name.is_empty());
        // SAFETY: reads a constant of the framework.
        v.setAccessibilityRole(Some(unsafe { objc2_app_kit::NSAccessibilityImageRole }));
        v.setAccessibilityLabel(Some(&ns(name)));
        Self(v)
    }

    /// VoiceOver says that this is a switch and not a picture.
    pub(super) fn act_as_switch(&self) {
        // SAFETY: reads constants of the framework.
        unsafe {
            self.0.setAccessibilityRole(Some(objc2_app_kit::NSAccessibilityCheckBoxRole));
            self.0.setAccessibilitySubrole(Some(objc2_app_kit::NSAccessibilitySwitchSubrole));
        }
    }

    /// VoiceOver says that this is a button and not a picture.
    pub(super) fn act_as_button(&self) {
        // SAFETY: reads a constant of the framework.
        self.0.setAccessibilityRole(Some(unsafe { objc2_app_kit::NSAccessibilityButtonRole }));
    }

    pub(super) fn say_state(&self, on: bool) {
        // SAFETY: a switch has a number as its value.
        unsafe { self.0.setAccessibilityValue(Some(&objc2_foundation::NSNumber::new_bool(on))) };
    }

    /// The closure gets the picture, because one that it holds itself would never be freed.
    pub fn on_touch(&self, f: impl Fn(&Self, Touch) -> bool + 'static) {
        self.0.ivars().on_touch.replace(Some(Rc::new(f)));
    }

    pub fn width(&self) -> f64 {
        self.0.bounds().size.width
    }

    pub fn redraw(&self) {
        self.0.setNeedsDisplay(true);
    }

    /// Starts a movement of this many seconds. A running one starts again. With *Reduce motion*, only the end
    /// is drawn. Returns whether it moves.
    pub fn play(&self, seconds: f64) -> bool {
        self.0.stop();
        let moves = animation_allowed() && self.0.window().is_some();
        if moves {
            self.0.ivars().started.set(CACurrentMediaTime());
            self.run(seconds);
        }
        self.redraw();
        moves
    }

    /// Keeps the picture moving for this long from now on, without starting again.
    pub fn keep_moving(&self, seconds: f64) {
        if self.0.ivars().link.borrow().is_none() {
            self.0.ivars().started.set(CACurrentMediaTime());
        }
        if self.0.window().is_some() {
            self.run(seconds);
        }
    }

    fn run(&self, seconds: f64) {
        let i = self.0.ivars();
        i.until.set(CACurrentMediaTime() + seconds);
        if i.link.borrow().is_some() {
            return;
        }
        // SAFETY: the view implements the selector; `stop` ends the link and with it the reference.
        let link = unsafe { self.0.displayLinkWithTarget_selector(&self.0, sel!(tick:)) };
        // SAFETY: the common modes keep the picture moving while a slider is dragged.
        unsafe {
            link.addToRunLoop_forMode(
                &objc2_foundation::NSRunLoop::mainRunLoop(),
                objc2_foundation::NSRunLoopCommonModes,
            );
        }
        i.link.replace(Some(link));
    }

    /// Does what the picture does when the pointer is there, without moving the real one.
    #[cfg(debug_assertions)]
    pub fn point_at(&self, x: f64, y: f64) {
        self.0.touch(Touch::Move { x, y, at: CACurrentMediaTime() });
    }

    /// Seconds on the clock that movements use.
    pub fn now() -> f64 {
        CACurrentMediaTime()
    }

    /// Puts a control on the picture. `x` is the position of its `anchor` (0 left edge, 0.5 center, 1 right
    /// edge) as a share of the width plus an offset; `y` is the distance of its center from the top.
    pub fn place(&self, v: &View, share: f64, offset: f64, y: f64, anchor: f64) {
        let v = &v.0;
        v.setTranslatesAutoresizingMaskIntoConstraints(false);
        self.0.addSubview(v);
        let guide = objc2_app_kit::NSLayoutGuide::new();
        self.0.addLayoutGuide(&guide);
        let own = match anchor {
            a if a < 0.25 => v.leadingAnchor(),
            a if a > 0.75 => v.trailingAnchor(),
            _ => v.centerXAnchor(),
        };
        for c in [
            guide.leadingAnchor().constraintEqualToAnchor(&self.0.leadingAnchor()),
            guide.widthAnchor().constraintEqualToAnchor_multiplier(&self.0.widthAnchor(), share),
            own.constraintEqualToAnchor_constant(&guide.trailingAnchor(), offset),
            v.centerYAnchor().constraintEqualToAnchor_constant(&self.0.topAnchor(), y),
        ] {
            c.setActive(true);
        }
    }

    pub fn view(&self) -> View {
        View(Retained::into_super(self.0.clone()))
    }
}
