//! A view that draws a picture with a closure, can move it for a while, and reports the pointer.

use super::{View, animation_allowed, mtm, ns};
use crate::guard::guard;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSAttributedStringNSStringDrawing, NSBezierPath, NSColor, NSEvent, NSFont, NSFontAttributeName,
    NSForegroundColorAttributeName, NSGradient, NSGraphicsContext, NSLineCapStyle, NSLineJoinStyle, NSShadow,
    NSTrackingArea, NSTrackingAreaOptions, NSView, NSWorkspace,
};
use objc2_foundation::{
    NSAffineTransform, NSArray, NSAttributedString, NSDictionary, NSObjectProtocol, NSPoint, NSRect, NSSize,
};
use objc2_quartz_core::{CACurrentMediaTime, CADisplayLink};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A color. The named ones follow light and dark mode and the contrast settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    /// Red, green, blue, and opacity from 0 to 1.
    Rgb(f64, f64, f64, f64),
    Text,
    Secondary,
    Tertiary,
    Separator,
    Background,
    /// The accent color of the user.
    Accent,
}

impl Ink {
    /// `0xRRGGBB`
    pub const fn hex(v: u32) -> Self {
        let part = [(v >> 16) & 0xFF, (v >> 8) & 0xFF, v & 0xFF];
        Self::Rgb(part[0] as f64 / 255.0, part[1] as f64 / 255.0, part[2] as f64 / 255.0, 1.0)
    }

    #[must_use]
    pub const fn faded(self, by: f64) -> Self {
        match self {
            Self::Rgb(r, g, b, a) => Self::Rgb(r, g, b, a * by),
            other => other,
        }
    }

    pub(super) fn color(self) -> Retained<NSColor> {
        match self {
            Self::Rgb(r, g, b, a) => NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a),
            Self::Text => NSColor::labelColor(),
            Self::Secondary => NSColor::secondaryLabelColor(),
            Self::Tertiary => NSColor::tertiaryLabelColor(),
            Self::Separator => NSColor::separatorColor(),
            Self::Background => NSColor::textBackgroundColor(),
            Self::Accent => NSColor::controlAccentColor(),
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

    #[must_use]
    pub fn close(self) -> Self {
        self.0.closePath();
        self
    }
}

/// How a text is set.
#[derive(Clone, Copy, Debug)]
pub struct Type {
    pub size: f64,
    /// −1 is thin, 0 regular, 0.3 semibold, 0.4 bold.
    pub weight: f64,
    pub ink: Ink,
    /// 0 starts at the point, 0.5 is centered on it, 1 ends there.
    pub anchor: f64,
}

impl Type {
    pub const fn small(ink: Ink) -> Self {
        Self { size: 11.0, weight: 0.0, ink, anchor: 0.0 }
    }

    #[must_use]
    pub const fn anchored(self, anchor: f64) -> Self {
        Self { anchor, ..self }
    }
}

/// Draws one frame.
pub struct Painter {
    pub width: f64,
    pub height: f64,
    pub dark: bool,
    /// The user wants more contrast.
    pub strong: bool,
    /// Seconds since the movement started. Without a movement it is infinite: the picture shows the end.
    pub time: f64,
}

impl Painter {
    pub fn fill(&self, s: &Shape, ink: Ink) {
        ink.color().setFill();
        s.0.fill();
    }

    pub fn stroke(&self, s: &Shape, ink: Ink, width: f64) {
        ink.color().setStroke();
        s.0.setLineWidth(width);
        s.0.stroke();
    }

    /// Fills from the top to the bottom.
    pub fn gradient(&self, s: &Shape, top: Ink, bottom: Ink) {
        self.gradient_at(s, top, bottom, 90.0);
    }

    /// Fills in a direction: 0 is from left to right, 90 from top to bottom.
    pub fn gradient_at(&self, s: &Shape, from: Ink, to: Ink, angle: f64) {
        let g =
            NSGradient::initWithStartingColor_endingColor(NSGradient::alloc(), &from.color(), &to.color());
        if let Some(g) = g {
            g.drawInBezierPath_angle(&s.0, angle);
        }
    }

    /// Everything drawn by `f` stays inside of the shape.
    pub fn clipped(&self, s: &Shape, f: impl FnOnce()) {
        Self::saved(|| {
            s.0.addClip();
            f();
        });
    }

    /// Everything drawn by `f` casts a shadow.
    pub fn shadowed(&self, down: f64, blur: f64, ink: Ink, f: impl FnOnce()) {
        Self::saved(|| {
            let s = NSShadow::new();
            // Shadows ignore the direction of the view's coordinates.
            s.setShadowOffset(NSSize::new(0.0, -down));
            s.setShadowBlurRadius(blur);
            s.setShadowColor(Some(&ink.color()));
            s.set();
            f();
        });
    }

    /// Moves the origin to a point, then turns (in degrees) and scales what `f` draws.
    pub fn placed(&self, x: f64, y: f64, turn: f64, scale: f64, f: impl FnOnce()) {
        Self::saved(|| {
            let t = NSAffineTransform::new();
            t.translateXBy_yBy(x, y);
            t.rotateByDegrees(turn);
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
        let font = NSFont::systemFontOfSize_weight(t.size, t.weight);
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

    pub fn text_width(&self, text: &str, t: Type) -> f64 {
        Self::string(text, t).size().width
    }
}

/// What the pointer does above the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Move(f64, f64),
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
type OnTouch = Rc<dyn Fn(Touch) -> bool>;

struct Ivars {
    draw: Draw,
    on_touch: RefCell<Option<OnTouch>>,
    link: RefCell<Option<Retained<CADisplayLink>>>,
    started: Cell<f64>,
    until: Cell<f64>,
    height: Cell<f64>,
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
                let strong = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast();
                let p = Painter { width: size.width, height: size.height, dark: self.dark(), strong, time };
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
            }
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking(&self) {
            guard((), || {
                for a in &self.trackingAreas() {
                    self.removeTrackingArea(&a);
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
        }
    }
);

impl Inner {
    fn dark(&self) -> bool {
        // SAFETY: reads constants of the framework.
        let names = unsafe { [NSAppearanceNameAqua, NSAppearanceNameDarkAqua] };
        self.effectiveAppearance()
            .bestMatchFromAppearancesWithNames(&NSArray::from_slice(&names))
            .is_some_and(|n| *n == *names[1])
    }

    fn touch(&self, t: Touch) -> bool {
        guard(false, || {
            let f = self.ivars().on_touch.borrow().clone();
            f.is_some_and(|f| f(t))
        })
    }

    fn pointer(&self, e: &NSEvent) {
        let p = self.convertPoint_fromView(e.locationInWindow(), None);
        self.touch(Touch::Move(p.x, p.y));
    }

    fn stop(&self) {
        // The link keeps this view alive until then.
        if let Some(l) = self.ivars().link.take() {
            l.invalidate();
        }
    }
}

#[derive(Clone)]
pub struct Canvas(Retained<Inner>);

impl Canvas {
    /// `name` is what VoiceOver says for the picture.
    pub fn new(name: &str, height: f64, draw: impl Fn(&Painter) + 'static) -> Self {
        let v = Inner::alloc(mtm()).set_ivars(Ivars {
            draw: Box::new(draw),
            on_touch: RefCell::new(None),
            link: RefCell::new(None),
            started: Cell::new(0.0),
            until: Cell::new(0.0),
            height: Cell::new(height),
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

    pub fn on_touch(&self, f: impl Fn(Touch) -> bool + 'static) {
        self.0.ivars().on_touch.replace(Some(Rc::new(f)));
    }

    pub fn width(&self) -> f64 {
        self.0.bounds().size.width
    }

    pub fn redraw(&self) {
        self.0.setNeedsDisplay(true);
    }

    /// Starts a movement of this many seconds. A running one starts again. With *Reduce motion*, only the end
    /// is drawn.
    pub fn play(&self, seconds: f64) {
        self.0.stop();
        if animation_allowed() && self.0.window().is_some() {
            self.0.ivars().started.set(CACurrentMediaTime());
            self.run(seconds);
        }
        self.redraw();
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
