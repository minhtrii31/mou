//! The icon in the menu bar and its menu.

use super::{Target, View, attach, mtm, ns};
use crate::guard::guard;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSBezierPath, NSControlStateValueOff, NSControlStateValueOn, NSImage, NSMenu,
    NSMenuDelegate, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};

/// One entry of a menu.
pub enum Item {
    Action {
        title: String,
        /// A symbol of the system, or nothing.
        symbol: &'static str,
        /// The key that chooses the entry together with Command.
        key: &'static str,
        checked: bool,
        enabled: bool,
        run: Box<dyn Fn()>,
    },
    /// Text that cannot be chosen.
    Info(String),
    /// Any view, for example one with a switch.
    Custom(View),
    Sub {
        title: String,
        items: Vec<Item>,
    },
    Separator,
}

impl Item {
    pub fn action(title: impl Into<String>, run: impl Fn() + 'static) -> Self {
        Self::Action {
            title: title.into(),
            symbol: "",
            key: "",
            checked: false,
            enabled: true,
            run: Box::new(run),
        }
    }

    #[must_use]
    pub fn with(mut self, new_symbol: &'static str, new_key: &'static str) -> Self {
        if let Self::Action { symbol, key, .. } = &mut self {
            (*symbol, *key) = (new_symbol, new_key);
        }
        self
    }

    pub fn choice(title: impl Into<String>, checked: bool, run: impl Fn() + 'static) -> Self {
        Self::Action { title: title.into(), symbol: "", key: "", checked, enabled: true, run: Box::new(run) }
    }
}

fn fill(menu: &NSMenu, items: Vec<Item>) {
    menu.removeAllItems();
    menu.setAutoenablesItems(false);
    for i in items {
        let m = match i {
            Item::Separator => NSMenuItem::separatorItem(mtm()),
            Item::Info(title) => {
                let m = NSMenuItem::new(mtm());
                m.setTitle(&ns(&title));
                m.setEnabled(false);
                m
            }
            Item::Custom(v) => {
                let m = NSMenuItem::new(mtm());
                // A menu takes the size of the view when it opens.
                let size = v.0.fittingSize();
                v.0.setFrameSize(size);
                m.setView(Some(&v.0));
                m
            }
            Item::Sub { title, items } => {
                let m = NSMenuItem::new(mtm());
                m.setTitle(&ns(&title));
                let sub = NSMenu::new(mtm());
                fill(&sub, items);
                m.setSubmenu(Some(&sub));
                m
            }
            Item::Action { title, symbol, key, checked, enabled, run } => {
                let m = NSMenuItem::new(mtm());
                m.setTitle(&ns(&title));
                m.setEnabled(enabled);
                m.setKeyEquivalent(&ns(key));
                if !symbol.is_empty() {
                    m.setImage(
                        NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(symbol), None)
                            .as_deref(),
                    );
                }
                m.setState(if checked { NSControlStateValueOn } else { NSControlStateValueOff });
                let t = Target::new(run);
                // SAFETY: the target implements the selector, and `attach` keeps it alive.
                unsafe {
                    m.setTarget(Some(&t));
                    m.setAction(Some(sel!(fire:)));
                }
                attach(&m, &t);
                m
            }
        };
        menu.addItem(&m);
    }
}

/// Opens a menu below a view.
pub fn open_menu(below: &View, items: Vec<Item>) {
    let menu = NSMenu::new(mtm());
    fill(&menu, items);
    let v = &below.0;
    let y = if v.isFlipped() { v.bounds().size.height + 6.0 } else { -6.0 };
    menu.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(0.0, y), Some(v));
}

type Build = Box<dyn Fn() -> Vec<Item>>;

struct Ivars {
    build: Build,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouMenuDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    // SAFETY: NSObjectProtocol has no rules to follow.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the method has the signature of the protocol.
    unsafe impl NSMenuDelegate for Delegate {
        #[unsafe(method(menuNeedsUpdate:))]
        fn update(&self, menu: &NSMenu) {
            guard((), || fill(menu, (self.ivars().build)()));
        }
    }
);

thread_local! {
    static OPEN: std::cell::RefCell<Option<Retained<NSMenu>>> = const { std::cell::RefCell::new(None) };
}

/// Closes the menu of the icon. A control inside of a menu does not do that by itself.
pub fn close_menu() {
    let m = OPEN.with(|m| m.borrow().clone());
    if let Some(m) = m {
        m.cancelTracking();
    }
}

pub struct StatusMenu {
    item: Retained<NSStatusItem>,
    _delegate: Retained<Delegate>,
}

/// mou's symbol: a mouse seen from above, whose wheel is a wave. Drawn here, so it is sharp at every size.
fn symbol(active: bool) -> Retained<NSImage> {
    let size = NSSize::new(18.0, 18.0);
    let draw = block2::RcBlock::new(move |_: NSRect| -> objc2::runtime::Bool {
        let rect = NSRect::new(NSPoint::new(4.25, 1.25), NSSize::new(9.5, 15.5));
        let body = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, 4.75, 4.75);
        body.setLineWidth(1.5);
        objc2_app_kit::NSColor::blackColor().set();
        body.stroke();
        let wave = NSBezierPath::new();
        wave.setLineWidth(1.5);
        wave.setLineCapStyle(objc2_app_kit::NSLineCapStyle::Round);
        if active {
            wave.moveToPoint(NSPoint::new(9.0, 13.6));
            wave.curveToPoint_controlPoint1_controlPoint2(
                NSPoint::new(9.0, 7.6),
                NSPoint::new(12.2, 11.4),
                NSPoint::new(5.8, 9.8),
            );
        } else {
            // Paused: the wheel stands still.
            wave.moveToPoint(NSPoint::new(7.4, 7.6));
            wave.lineToPoint(NSPoint::new(7.4, 12.0));
            wave.moveToPoint(NSPoint::new(10.6, 7.6));
            wave.lineToPoint(NSPoint::new(10.6, 12.0));
        }
        wave.stroke();
        objc2::runtime::Bool::YES
    });
    let i = NSImage::imageWithSize_flipped_drawingHandler(size, false, &draw);
    // The menu bar chooses the color.
    i.setTemplate(true);
    i
}

impl StatusMenu {
    /// `build` is called each time the menu opens.
    pub fn new(build: impl Fn() -> Vec<Item> + 'static) -> Self {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let d = Delegate::alloc(mtm()).set_ivars(Ivars { build: Box::new(build) });
        // SAFETY: NSObject's `init` has this signature.
        let d: Retained<Delegate> = unsafe { msg_send![super(d), init] };
        let menu = NSMenu::new(mtm());
        menu.setDelegate(Some(ProtocolObject::from_ref(&*d)));
        item.setMenu(Some(&menu));
        OPEN.with(|m| m.replace(Some(menu.clone())));
        let s = Self { item, _delegate: d };
        s.set_state(true, "mou");
        s
    }

    pub fn set_state(&self, active: bool, description: &str) {
        if let Some(b) = self.item.button(mtm()) {
            b.setImage(Some(&symbol(active)));
            b.setAccessibilityLabel(Some(&ns(description)));
            b.setToolTip(Some(&ns(description)));
        }
    }
}

impl Drop for StatusMenu {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}
