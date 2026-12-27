//! Displays, and frames in step with them.

use crate::event::cg_point;
use crate::guard::guard;
use mou_core::types::{Ns, Point, Rect};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, DefinedClass, MainThreadMarker, define_class, msg_send, sel};
use objc2_app_kit::NSScreen;
use objc2_core_graphics::{CGDisplayBounds, CGGetDisplaysWithPoint};
use objc2_foundation::{NSNumber, NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSString};
use objc2_quartz_core::CADisplayLink;
use std::cell::RefCell;

#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub id: u32,
    pub name: String,
    /// In the coordinates of events: the origin is at the top left of the main display.
    pub frame: Rect,
    /// Without the menu bar and the Dock.
    pub usable: Rect,
}

fn id_of(s: &NSScreen) -> Option<u32> {
    let v = s.deviceDescription().objectForKey(&NSString::from_str("NSScreenNumber"))?;
    Some(v.downcast_ref::<NSNumber>()?.unsignedIntValue())
}

pub fn list(mtm: MainThreadMarker) -> Vec<Display> {
    let screens = NSScreen::screens(mtm);
    // AppKit counts from the bottom of the main display.
    let height = screens.firstObject().map_or(0.0, |s| s.frame().size.height);
    screens
        .iter()
        .filter_map(|s| {
            let id = id_of(&s)?;
            let b = CGDisplayBounds(id);
            let v = s.visibleFrame();
            Some(Display {
                id,
                name: s.localizedName().to_string(),
                frame: Rect { x: b.origin.x, y: b.origin.y, w: b.size.width, h: b.size.height },
                usable: Rect {
                    x: v.origin.x,
                    y: height - v.origin.y - v.size.height,
                    w: v.size.width,
                    h: v.size.height,
                },
            })
        })
        .collect()
}

/// The display under a point.
pub fn at(p: Point) -> Option<u32> {
    let (mut id, mut count) = (0, 0);
    // SAFETY: both pointers are valid, and the capacity is 1.
    let r = unsafe { CGGetDisplaysWithPoint(cg_point(p), 1, &raw mut id, &raw mut count) };
    (r.0 == 0 && count == 1).then_some(id)
}

type OnFrame = Box<dyn FnMut(Ns)>;

struct RelayIvars {
    /// Empty until the thread that wants the frames has set it.
    on_frame: RefCell<Option<OnFrame>>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[name = "MouFrameRelay"]
    #[ivars = RelayIvars]
    struct Relay;

    // SAFETY: NSObjectProtocol has no rules to follow.
    unsafe impl NSObjectProtocol for Relay {}

    impl Relay {
        // SAFETY: the signature is the one a display link calls.
        #[unsafe(method(frame:))]
        fn frame(&self, link: &CADisplayLink) {
            guard((), || {
                if let Ok(mut f) = self.ivars().on_frame.try_borrow_mut()
                    && let Some(f) = &mut *f
                {
                    f((link.targetTimestamp() * 1e9) as Ns);
                }
            });
        }
    }
);

/// A display link that was created on the main thread and is about to move to another one.
pub struct LinkSeed {
    link: Retained<CADisplayLink>,
    relay: Retained<Relay>,
}

// SAFETY: a CADisplayLink does nothing until it is added to a run loop. The seed is used by exactly one
// thread, the one that calls `FrameLink::start`, and reference counts are atomic.
unsafe impl Send for LinkSeed {}

/// Prepares a link for every display.
pub fn link_seeds(mtm: MainThreadMarker) -> Vec<(u32, LinkSeed)> {
    NSScreen::screens(mtm)
        .iter()
        .filter_map(|s| {
            let id = id_of(&s)?;
            let relay = Relay::alloc().set_ivars(RelayIvars { on_frame: RefCell::new(None) });
            // SAFETY: NSObject's `init` has this signature.
            let relay: Retained<Relay> = unsafe { msg_send![super(relay), init] };
            let target: &AnyObject = &relay;
            // SAFETY: the target implements the selector, and the link keeps it alive.
            let link = unsafe { s.displayLinkWithTarget_selector(target, sel!(frame:)) };
            link.setPaused(true);
            Some((id, LinkSeed { link, relay }))
        })
        .collect()
}

/// Calls a closure for each frame of one display, on the thread that started it.
pub struct FrameLink {
    link: Retained<CADisplayLink>,
    relay: Retained<Relay>,
}

impl FrameLink {
    /// Adds the link to the current thread's run loop, paused.
    pub fn start(seed: LinkSeed, on_frame: impl FnMut(Ns) + 'static) -> Self {
        let LinkSeed { link, relay } = seed;
        *relay.ivars().on_frame.borrow_mut() = Some(Box::new(on_frame));
        // SAFETY: this is the current thread's own run loop, and the mode is a constant.
        unsafe { link.addToRunLoop_forMode(&NSRunLoop::currentRunLoop(), NSRunLoopCommonModes) };
        Self { link, relay }
    }

    pub fn set_running(&self, on: bool) {
        if self.link.isPaused() == on {
            self.link.setPaused(!on);
        }
    }
}

impl Drop for FrameLink {
    fn drop(&mut self) {
        self.link.invalidate();
        if let Ok(mut f) = self.relay.ivars().on_frame.try_borrow_mut() {
            f.take();
        }
    }
}
