//! Menus: the one of the icon in the menu bar, and the main menu.

use super::canvas::{Canvas, Touch, picture};
use super::controls::symbol_image;
use super::{
    Align, Ink, Label, Shape, Style, Target, View, attach, column, commit_typing, mtm, ns, padded, row,
    spacer,
};
use crate::guard::guard;
use mou_core::text::t;
use objc2::rc::Retained;
use objc2::runtime::{ProtocolObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSAutoresizingMaskOptions, NSControlBorderShape, NSControlStateValueOff,
    NSControlStateValueOn, NSEventModifierFlags, NSImage, NSImageSymbolConfiguration, NSMenu, NSMenuDelegate,
    NSMenuItem, NSMenuItemBadge, NSPopUpButton, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSPoint, NSSize};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// One entry of a menu.
pub enum Item {
    Action {
        title: String,
        /// A line symbol in front of the title. Empty for none.
        symbol: &'static str,
        /// A short text at the right edge.
        badge: String,
        /// Something needs attention: an orange sign in front of the title.
        warning: bool,
        /// See [`Item::key`].
        key: &'static str,
        checked: bool,
        enabled: bool,
        run: Box<dyn Fn()>,
    },
    /// The name of the app with a switch, and below it whether it works. Built again for each change, because the
    /// menu stays open.
    Head {
        state: Rc<dyn Fn() -> (String, Option<bool>)>,
        run: Rc<dyn Fn(bool)>,
    },
    /// A title for the entries below it.
    Header(String),
    /// Something every Mac app has. Whoever has the keyboard answers it.
    Standard(Standard),
    Sub {
        title: String,
        symbol: &'static str,
        badge: String,
        items: Vec<Item>,
    },
    Separator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standard {
    About,
    Hide,
    HideOthers,
    ShowAll,
    Quit,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Minimize,
    Zoom,
    Close,
    AllToFront,
}

impl Standard {
    /// Title, action, and the key that goes with Command.
    fn parts(self) -> (&'static str, Sel, &'static str) {
        match self {
            Self::About => (t("About mou"), sel!(orderFrontStandardAboutPanel:), ""),
            Self::Hide => (t("Hide mou"), sel!(hide:), "h"),
            Self::HideOthers => (t("Hide Others"), sel!(hideOtherApplications:), "h"),
            Self::ShowAll => (t("Show All"), sel!(unhideAllApplications:), ""),
            Self::Quit => (t("Quit mou"), sel!(terminate:), "q"),
            Self::Undo => (t("Undo"), sel!(undo:), "z"),
            Self::Redo => (t("Redo"), sel!(redo:), "Z"),
            Self::Cut => (t("Cut"), sel!(cut:), "x"),
            Self::Copy => (t("Copy"), sel!(copy:), "c"),
            Self::Paste => (t("Paste"), sel!(paste:), "v"),
            Self::SelectAll => (t("Select All"), sel!(selectAll:), "a"),
            Self::Minimize => (t("Minimize"), sel!(performMiniaturize:), "m"),
            Self::Zoom => (t("Zoom"), sel!(performZoom:), ""),
            Self::Close => (t("Close"), sel!(performClose:), "w"),
            Self::AllToFront => (t("Bring All to Front"), sel!(arrangeInFront:), ""),
        }
    }

    fn item(self) -> Retained<NSMenuItem> {
        let (title, action, key) = self.parts();
        // SAFETY: a standard action of the responder chain.
        let m = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm()),
                &ns(title),
                Some(action),
                &ns(key),
            )
        };
        if self == Self::HideOthers {
            m.setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
        }
        m
    }
}

impl Item {
    pub fn action(title: impl Into<String>, run: impl Fn() + 'static) -> Self {
        Self::choice(title, false, run)
    }

    /// With a key that chooses the entry together with Command. A `^` in front adds Control.
    #[must_use]
    pub fn key(mut self, new: &'static str) -> Self {
        if let Self::Action { key, .. } = &mut self {
            *key = new;
        }
        self
    }

    #[must_use]
    pub fn warning(mut self) -> Self {
        if let Self::Action { warning, .. } = &mut self {
            *warning = true;
        }
        self
    }

    /// A line symbol in front of the title.
    #[must_use]
    pub fn symbol(mut self, name: &'static str) -> Self {
        if let Self::Action { symbol, .. } | Self::Sub { symbol, .. } = &mut self {
            *symbol = name;
        }
        self
    }

    /// A short text at the right edge.
    #[must_use]
    pub fn badge(mut self, text: impl Into<String>) -> Self {
        if let Self::Action { badge, .. } | Self::Sub { badge, .. } = &mut self {
            *badge = text.into();
        }
        self
    }

    pub fn sub(title: impl Into<String>, items: Vec<Item>) -> Self {
        Self::Sub { title: title.into(), symbol: "", badge: String::new(), items }
    }

    #[must_use]
    pub fn enabled(mut self, on: bool) -> Self {
        if let Self::Action { enabled, .. } = &mut self {
            *enabled = on;
        }
        self
    }

    pub fn choice(title: impl Into<String>, checked: bool, run: impl Fn() + 'static) -> Self {
        Self::Action {
            title: title.into(),
            symbol: "",
            badge: String::new(),
            warning: false,
            key: "",
            checked,
            enabled: true,
            run: Box::new(run),
        }
    }
}

/// macOS 27 hides pictures in menus unless an entry asks for its own.
pub(super) fn show_image(m: &NSMenuItem, i: &NSImage) {
    m.setImage(Some(i));
    let show = sel!(setPreferredImageVisibility:);
    // SAFETY: new in macOS 27 and not yet in the bindings. It takes an integer, and 1 means visible.
    unsafe {
        if msg_send![m, respondsToSelector: show] {
            let () = msg_send![m, setPreferredImageVisibility: 1_isize];
        }
    }
}

fn decorate(m: &NSMenuItem, symbol: &str, badge: &str) {
    if let Some(i) = symbol_image(symbol, 13.0).filter(|_| !symbol.is_empty()) {
        show_image(m, &i);
    }
    if !badge.is_empty() {
        m.setBadge(Some(&NSMenuItemBadge::initWithString(NSMenuItemBadge::alloc(), &ns(badge))));
    }
}

/// The parts of the first entry that change while the menu is open.
struct Head {
    note: Label,
    switch: Lever,
    state: Rc<dyn Fn() -> (String, Option<bool>)>,
}

impl Head {
    fn update(&self) {
        let (text, on) = (self.state)();
        self.note.set(&text);
        self.switch.set(on == Some(true));
        self.switch.canvas.view().set_hidden(on.is_none());
    }
}

/// A switch for a menu. The one of AppKit is gray there, on or off, because mou is not the app in front then.
#[derive(Clone)]
struct Lever {
    canvas: Canvas,
    on: Rc<Cell<bool>>,
}

impl Lever {
    const SIZE: (f64, f64) = (40.0, 20.0);

    fn new(name: &str, run: Rc<dyn Fn(bool)>) -> Self {
        let on = Rc::new(Cell::new(false));
        let o = on.clone();
        let canvas = Canvas::new(name, Self::SIZE.1, move |p| {
            let done = 1.0 - (1.0 - (p.time / 0.18).min(1.0)).powi(3);
            let share = if o.get() { done } else { 1.0 - done };
            let ground = Shape::rect(0.0, 0.0, p.width, p.height, p.height / 2.0);
            p.fill(&ground, if p.strong { Ink::Secondary } else { Ink::Tertiary });
            p.faint(share, || p.fill(&ground, Ink::Accent));
            let (w, h) = (23.0, p.height - 4.0);
            p.fill(&Shape::rect(2.0 + share * (p.width - w - 4.0), 2.0, w, h, h / 2.0), Ink::Knob);
        });
        canvas.act_as_switch();
        let o = on.clone();
        canvas.on_touch(move |_, e| {
            if e == Touch::Button(0, true) {
                run(!o.get());
            }
            matches!(e, Touch::Button(0, _))
        });
        Self { canvas, on }
    }

    fn set(&self, on: bool) {
        self.canvas.say_state(on);
        if self.on.replace(on) != on {
            self.canvas.play(0.18);
        }
    }
}

thread_local! {
    static HEAD: RefCell<Option<Rc<Head>>> = const { RefCell::new(None) };
}

/// The name, what counts now, and a switch, as in the menus of macOS for Wi-Fi and sound.
fn head(state: Rc<dyn Fn() -> (String, Option<bool>)>, run: Rc<dyn Fn(bool)>) -> Retained<NSMenuItem> {
    let note = Label::new("", Style::Note).unbroken();
    let switch = Lever::new("mou", run);
    let name = Label::new("mou", Style::Heading).unbroken();
    let texts = column(1.0, vec![name.view(), note.view()]);
    let lever = switch.canvas.view().width(Lever::SIZE.0).height(Lever::SIZE.1);
    let content = padded(row(12.0, Align::Center, vec![texts, spacer(), lever]), 14.0, 5.0);
    let v = &content.0;
    // The menu makes it as wide as its longest entry.
    v.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    v.setTranslatesAutoresizingMaskIntoConstraints(true);
    v.setFrameSize(NSSize::new(248.0, 44.0));
    let m = NSMenuItem::new(mtm());
    m.setTitle(&ns("mou"));
    m.setView(Some(v));
    let h = Rc::new(Head { note, switch, state });
    h.update();
    HEAD.set(Some(h));
    m
}

/// What is being typed belongs to what was there before the choice.
fn after_typing(run: Box<dyn Fn()>) -> impl Fn() + 'static {
    move || {
        commit_typing(NSApplication::sharedApplication(mtm()).keyWindow());
        run();
    }
}

fn fill(menu: &NSMenu, items: Vec<Item>) {
    menu.removeAllItems();
    add(menu, items);
}

fn add(menu: &NSMenu, items: Vec<Item>) {
    for i in items {
        let m = match i {
            Item::Separator => NSMenuItem::separatorItem(mtm()),
            Item::Head { state, run } => head(state, run),
            Item::Header(title) => NSMenuItem::sectionHeaderWithTitle(&ns(&title), mtm()),
            Item::Standard(s) => s.item(),
            Item::Sub { title, symbol, badge, items } => {
                let m = NSMenuItem::new(mtm());
                m.setTitle(&ns(&title));
                decorate(&m, symbol, &badge);
                let sub = NSMenu::new(mtm());
                fill(&sub, items);
                m.setSubmenu(Some(&sub));
                m
            }
            Item::Action { title, symbol, badge, warning, key, checked, enabled, run } => {
                let m = NSMenuItem::new(mtm());
                m.setTitle(&ns(&title));
                decorate(&m, symbol, &badge);
                m.setKeyEquivalent(&ns(key.trim_start_matches('^')));
                if key.starts_with('^') {
                    let both = NSEventModifierFlags::Command | NSEventModifierFlags::Control;
                    m.setKeyEquivalentModifierMask(both);
                }
                if warning && let Some(i) = symbol_image("exclamationmark.triangle", 13.0) {
                    let orange = NSArray::from_retained_slice(&[Ink::Warning.color()]);
                    let c = NSImageSymbolConfiguration::configurationWithPaletteColors(&orange);
                    show_image(&m, &i.imageWithSymbolConfiguration(&c).unwrap_or(i));
                }
                m.setState(if checked { NSControlStateValueOn } else { NSControlStateValueOff });
                // Without an action, a menu shows the entry as switched off.
                if enabled {
                    let t = Target::new(after_typing(run));
                    // SAFETY: the target implements the selector, and `attach` keeps it alive.
                    unsafe {
                        m.setTarget(Some(&t));
                        m.setAction(Some(sel!(fire:)));
                    }
                    attach(&m, &t);
                }
                m
            }
        };
        menu.addItem(&m);
    }
}

/// The menu for a right click. `build` is called each time it opens.
pub(super) fn context_menu(build: impl Fn() -> Vec<Item> + 'static) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm());
    attach_delegate(&menu, Box::new(build), false);
    menu
}

/// Opens a menu below a view.
pub fn open_menu(below: &View, items: Vec<Item>) {
    let menu = NSMenu::new(mtm());
    fill(&menu, items);
    let v = &below.0;
    let y = if v.isFlipped() { v.bounds().size.height + 6.0 } else { -6.0 };
    menu.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(0.0, y), Some(v));
}

/// A button that opens a menu. Its title says what counts now.
#[derive(Clone)]
pub struct MenuButton(Retained<NSPopUpButton>);

impl MenuButton {
    /// `name` is what VoiceOver says. `build` is called each time the menu opens.
    pub fn new(name: &str, build: impl Fn() -> Vec<Item> + 'static) -> Self {
        let b = NSPopUpButton::new(mtm());
        b.setPullsDown(true);
        b.setBorderShape(NSControlBorderShape::Capsule);
        b.setAccessibilityLabel(Some(&ns(name)));
        // The first entry of such a menu is the title of the button.
        b.addItemWithTitle(&ns(name));
        if let Some(menu) = b.menu() {
            attach_delegate(&menu, Box::new(build), true);
        }
        Self(b)
    }

    pub fn set_title(&self, t: &str) {
        self.0.setTitle(&ns(t));
    }

    pub fn set_name(&self, t: &str) {
        self.0.setAccessibilityLabel(Some(&ns(t)));
        self.0.setToolTip(Some(&ns(t)));
    }

    pub fn view(&self) -> View {
        View(Retained::into_super(Retained::into_super(Retained::into_super(self.0.clone()))))
    }
}

type Build = Box<dyn Fn() -> Vec<Item>>;

struct Ivars {
    build: Build,
    /// The first entry is the title of a button and stays.
    titled: bool,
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
            guard((), || self.build(menu));
        }
    }
);

impl Delegate {
    fn build(&self, menu: &NSMenu) {
        let i = self.ivars();
        let items = (i.build)();
        if i.titled {
            while menu.numberOfItems() > 1 {
                menu.removeItemAtIndex(1);
            }
            add(menu, items);
        } else {
            fill(menu, items);
        }
    }
}

/// A menu of the menu bar.
pub enum Menu {
    /// The entries never change.
    Fixed(Vec<Item>),
    /// Built each time it is needed.
    Live(Box<dyn Fn() -> Vec<Item>>),
    /// Where macOS lists the open windows.
    Windows(Vec<Item>),
}

/// Replaces the main menu, at the start and when the language changes.
pub fn set_main_menu(menus: Vec<(&str, Menu)>) {
    let bar = NSMenu::new(mtm());
    let app = NSApplication::sharedApplication(mtm());
    for (title, content) in menus {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm()), &ns(title));
        match content {
            Menu::Fixed(items) => fill(&menu, items),
            Menu::Live(build) => attach_builder(&menu, build),
            Menu::Windows(items) => {
                fill(&menu, items);
                app.setWindowsMenu(Some(&menu));
            }
        }
        let holder = NSMenuItem::new(mtm());
        holder.setSubmenu(Some(&menu));
        bar.addItem(&holder);
    }
    app.setMainMenu(Some(&bar));
}

/// `build` is called each time the menu opens.
fn attach_builder(menu: &NSMenu, build: Build) {
    attach_delegate(menu, build, false).build(menu);
}

fn attach_delegate(menu: &NSMenu, build: Build, titled: bool) -> Retained<Delegate> {
    let d = Delegate::alloc(mtm()).set_ivars(Ivars { build, titled });
    // SAFETY: NSObject's `init` has this signature.
    let d: Retained<Delegate> = unsafe { msg_send![super(d), init] };
    menu.setDelegate(Some(ProtocolObject::from_ref(&*d)));
    attach(menu, &d);
    d
}

pub struct StatusMenu {
    menu: Retained<NSMenu>,
    /// Hiding it takes it out of the menu bar. macOS could hide it, too, but would write that into a file of its own.
    item: RefCell<Option<Retained<NSStatusItem>>>,
}

/// mou's mark in one color: a mouse from above, with one button of glass as in the icon of the app. While mou is
/// paused, all of it is only an outline. Drawn here, so it is sharp at every size.
fn symbol(active: bool) -> Retained<NSImage> {
    const MIDDLE: f64 = 9.0;
    const RADIUS: f64 = 5.75;
    const LINE: f64 = 1.2;
    // The points of an arc around the upper or lower center, from one angle to another.
    let arc = |y: f64, r: f64, from: f64, to: f64| {
        (0..=16).map(move |i| {
            let a = (from + (to - from) * f64::from(i) / 16.0).to_radians();
            (MIDDLE + r * a.cos(), y - r * a.sin())
        })
    };
    // `inset` is half of the line around a part, so that all parts have the same outer edge.
    let button = move |side: f64, inset: f64| {
        let (r, inner, bottom) = (RADIUS - inset, 1.55 + inset, 7.6 - inset);
        let start = (inner / r).acos().to_degrees();
        let points = arc(6.95, r, start, 0.0).chain([(MIDDLE + r, bottom), (MIDDLE + inner, bottom)]);
        Shape::polyline(points.map(|(x, y)| (MIDDLE + (x - MIDDLE) * side, y))).close()
    };
    let palm = move |inset: f64| {
        let (r, top) = (RADIUS - inset, 8.9 + inset);
        Shape::polyline([(MIDDLE - r, top), (MIDDLE + r, top)].into_iter().chain(arc(11.05, r, 0.0, -180.0)))
            .close()
    };
    let i = picture(18.0, 18.0, move |p| {
        let part = |shape: &dyn Fn(f64) -> Shape, solid: bool| {
            if solid {
                let s = shape(0.2);
                p.fill(&s, Ink::Text);
                p.stroke(&s, Ink::Text, 0.4);
            } else {
                p.stroke(&shape(LINE / 2.0), Ink::Text, LINE);
            }
        };
        part(&|i| button(-1.0, i), false);
        part(&|i| button(1.0, i), active);
        part(&palm, active);
        p.stroke(&Shape::polyline([(MIDDLE, 3.0), (MIDDLE, 6.6)]), Ink::Text, 1.5);
    });
    // The menu bar chooses the color.
    i.setTemplate(true);
    i
}

impl StatusMenu {
    /// The menu as a window of its own, for pictures.
    #[cfg(debug_assertions)]
    pub fn picture(&self, file: &std::path::Path, dark: bool) {
        super::window::picture_of_menu(&self.menu, file, dark);
    }

    /// `build` is called each time the menu opens. The icon appears with the first state.
    pub fn new(build: impl Fn() -> Vec<Item> + 'static) -> Self {
        let menu = NSMenu::new(mtm());
        attach_builder(&menu, Box::new(build));
        Self { menu, item: RefCell::new(None) }
    }

    /// Whether the icon is in the menu bar.
    pub fn is_shown(&self) -> bool {
        self.item.borrow().is_some()
    }

    pub fn show(&self, on: bool) {
        if on == self.is_shown() {
            return;
        }
        let bar = NSStatusBar::systemStatusBar();
        if on {
            let item = bar.statusItemWithLength(NSVariableStatusItemLength);
            item.setMenu(Some(&self.menu));
            self.item.replace(Some(item));
        } else if let Some(item) = self.item.take() {
            bar.removeStatusItem(&item);
        }
    }

    /// The mark, what VoiceOver says for it, and the switch of the menu if it is open.
    pub fn set_state(&self, active: bool, description: &str) {
        if let Some(b) = self.item.borrow().as_ref().and_then(|i| i.button(mtm())) {
            b.setImage(Some(&symbol(active)));
            b.setAccessibilityLabel(Some(&ns(description)));
            b.setToolTip(Some(&ns(description)));
        }
        let head = HEAD.with_borrow(Clone::clone);
        if let Some(h) = head {
            h.update();
        }
    }
}

impl Drop for StatusMenu {
    fn drop(&mut self) {
        self.show(false);
    }
}
