//! Menus: those of buttons, and the main menu. What the icon in the menu bar opens is in `panel.rs`.

use super::controls::symbol_image;
use super::{Ink, Target, View, attach, commit_typing, mtm, ns};
use crate::guard::guard;
use mou_core::text::t;
use objc2::rc::Retained;
use objc2::runtime::{ProtocolObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSControlBorderShape, NSControlStateValueOff, NSControlStateValueOn,
    NSEventModifierFlags, NSImage, NSImageSymbolConfiguration, NSMenu, NSMenuDelegate, NSMenuItem,
    NSMenuItemBadge, NSPopUpButton,
};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSPoint};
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

type Menus = Rc<dyn Fn() -> Vec<(&'static str, Menu)>>;

thread_local! {
    /// The main menu that nothing has needed so far.
    static WAITING: RefCell<Option<Menus>> = const { RefCell::new(None) };
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// Sets the main menu, at the start and when the language changes. It only appears together with a window, and makes macOS
/// load much that mou does not need in the background, so it waits for the first one.
pub fn set_main_menu(menus: impl Fn() -> Vec<(&'static str, Menu)> + 'static) {
    WAITING.set(Some(Rc::new(menus)));
    if INSTALLED.get() {
        need_main_menu();
    }
}

/// Before anything opens that can have the keyboard.
pub(super) fn need_main_menu() {
    if let Some(menus) = WAITING.take() {
        INSTALLED.set(true);
        install(menus());
    }
}

/// The titles in the menu bar of macOS.
#[cfg(debug_assertions)]
pub fn main_menu_titles() -> Vec<String> {
    let bar = NSApplication::sharedApplication(mtm()).mainMenu();
    let menus = bar.iter().flat_map(|b| b.itemArray().to_vec()).filter_map(|i| i.submenu());
    menus.map(|m| m.title().to_string()).collect()
}

fn install(menus: Vec<(&str, Menu)>) {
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
