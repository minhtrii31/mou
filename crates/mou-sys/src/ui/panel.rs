//! The icon in the menu bar and the panel of glass that it opens.
//!
//! It is a window of its own, because macOS draws the ground of a real menu almost opaque and lets nobody change it.
//! So everything a menu does by itself is done here: the keyboard, the highlight, and going away.

use super::canvas::{Canvas, Touch, picture};
use super::menu::Item;
use super::{
    Align, Ink, Label, Shape, Style, Symbol, View, animation_allowed, column, commit_typing, mtm, ns, padded,
    row, sections, spacer,
};
use crate::guard::guard;
use crate::runloop::Timer;
use crate::time;
use mou_core::types::MS;
use objc2::rc::{Retained, Weak as WeakObject};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSAnimatablePropertyContainer, NSAnimationContext, NSApplication, NSBackingStoreType,
    NSBox, NSBoxType, NSColor, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSGlassEffectView,
    NSImage, NSPanel, NSPopUpMenuWindowLevel, NSScreen, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSEdgeInsets, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// The corners of the glass. Those of a row have the same center.
const RADIUS: f64 = 18.0;
/// Between the edge of the glass and the highlight of a row.
const EDGE: f64 = 6.0;
const ROW: f64 = 28.0;
/// The glass casts its own shadow and needs room for it. A window without that room shows its square corners.
const SHADOW: f64 = 40.0;
/// Where the symbol of a row starts, and how much further its title does.
const START: f64 = 10.0;
const INDENT: f64 = 24.0;
/// As wide as the longest row needs, but the name of an app must not make it as wide as a window.
const WIDTH: (f64, f64) = (268.0, 380.0);

/// A switch for the panel. The one of AppKit is gray there, on or off, because mou is not the app in front then.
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

/// The first lines: the name, what counts now, and a switch, as in the panels of macOS for Wi-Fi and sound.
struct Head {
    note: Label,
    switch: Lever,
    state: State,
}

impl Head {
    fn new(state: State, run: Rc<dyn Fn(bool)>) -> (Self, View) {
        let note = Label::new("", Style::Note).unbroken();
        let switch = Lever::new("mou", run);
        let texts = column(1.0, vec![Label::new("mou", Style::Heading).unbroken().view(), note.view()]);
        let lever = switch.canvas.view().width(Lever::SIZE.0).height(Lever::SIZE.1);
        let v = padded(row(12.0, Align::Center, vec![texts, spacer(), lever]), START, 5.0);
        let h = Self { note, switch, state };
        h.update();
        (h, v)
    }

    fn update(&self) {
        let (text, on) = (self.state)();
        self.note.set(&text);
        self.switch.set(on == Some(true));
        self.switch.canvas.view().set_hidden(on.is_none());
    }
}

enum What {
    Run(Rc<dyn Fn()>),
    /// Shows or hides the rows below it.
    Unfold {
        rows: View,
        arrow: Symbol,
    },
    Nothing,
}

struct Entry {
    /// Checks find a row by it.
    #[cfg(debug_assertions)]
    title: String,
    /// The key that chooses it together with Command.
    key: &'static str,
    canvas: Canvas,
    what: What,
    /// The rows it belongs to, if they can be hidden.
    inside: Option<usize>,
}

/// The rows while they are being put together.
struct Rows {
    entries: Vec<Entry>,
    chosen: Rc<Cell<Option<usize>>>,
    panel: Weak<Panel>,
    /// What the widest one needs.
    width: f64,
}

impl Rows {
    fn views(&mut self, items: Vec<Item>, inside: Option<usize>) -> Vec<View> {
        let mut out = Vec::new();
        for i in items {
            match i {
                // Rows that belong to another one stay together.
                Item::Separator if inside.is_some() => {}
                Item::Separator => out.push(line()),
                Item::Header(title) => {
                    out.push(padded(Label::new(&title, Style::Note).unbroken().view(), START, 5.0));
                }
                // Only the main menu has these.
                Item::Standard(_) => {}
                Item::Action { title, symbol, badge, warning, key, checked, enabled, run } => {
                    let symbol = match (warning, checked) {
                        (true, _) => "exclamationmark.triangle",
                        (_, true) => "checkmark",
                        _ => symbol,
                    };
                    let sign = (!symbol.is_empty()).then(|| Symbol::new(symbol, 13.0));
                    if let Some(s) = &sign {
                        s.tint(if warning { Ink::Warning } else { Ink::Text });
                    }
                    let keys = format!("⌘{}", key.to_uppercase());
                    let right = if key.is_empty() { badge } else { keys };
                    let right = (!right.is_empty()).then(|| {
                        let l = Label::new(&right, Style::Body).unbroken().subdued();
                        (l.0.intrinsicContentSize().width, l.view())
                    });
                    let what = if enabled { What::Run(run.into()) } else { What::Nothing };
                    out.push(self.add(title, key, sign, right, what, inside));
                }
                Item::Sub { title, symbol, badge, items } => {
                    let sign = (!symbol.is_empty()).then(|| Symbol::new(symbol, 13.0));
                    sign.iter().for_each(|s| s.tint(Ink::Text));
                    let arrow = Symbol::new("chevron.right", 11.0);
                    arrow.tint(Ink::Secondary);
                    let now = Label::new(&badge, Style::Body).single_line().subdued();
                    let width = now.0.intrinsicContentSize().width.min(120.0);
                    let right = row(6.0, Align::Center, vec![now.view().max_width(120.0), arrow.view()]);
                    let at = self.entries.len();
                    let rows = View(objc2_app_kit::NSView::new(mtm()));
                    let what = What::Unfold { rows: rows.clone(), arrow };
                    out.push(self.add(title, "", sign, Some((width + 18.0, right)), what, inside));
                    let below = sections(0.0, self.views(items, Some(at)));
                    super::layout::pin(&rows.0, &below.0, super::layout::NONE, true);
                    rows.0.setHidden(true);
                    out.push(rows);
                }
            }
        }
        out
    }

    fn add(
        &mut self,
        title: String,
        key: &'static str,
        sign: Option<Symbol>,
        right: Option<(f64, View)>,
        what: What,
        inside: Option<usize>,
    ) -> View {
        let at = self.entries.len();
        let chosen = self.chosen.clone();
        let canvas = Canvas::new(&title, ROW, move |p| {
            if chosen.get() == Some(at) {
                let s = Shape::rect(0.0, 0.0, p.width, p.height, RADIUS - EDGE);
                p.fill_faded(&s, Ink::Text, if p.strong { 0.25 } else { 0.12 });
            }
        });
        canvas.act_as_button();
        let start = if inside.is_some() { START + INDENT } else { START };
        if let Some(s) = sign {
            // Symbols differ in width, so they share a center and not an edge.
            canvas.place(&s.view(), 0.0, start + 8.0, ROW / 2.0, 0.5);
        }
        let label = Label::new(&title, Style::Body).single_line();
        if matches!(what, What::Nothing) {
            label.0.setTextColor(Some(&Ink::Tertiary.color()));
        }
        // VoiceOver reads the row and not its parts.
        label.0.setAccessibilityElement(false);
        let start = start + INDENT;
        let end = START + right.as_ref().map_or(0.0, |r| r.0 + 16.0);
        self.width = self.width.max(start + label.0.intrinsicContentSize().width.ceil() + end);
        canvas.place(&label.view().max_width(WIDTH.1 - 2.0 * EDGE - start - end), 0.0, start, ROW / 2.0, 0.0);
        if let Some((_, v)) = right {
            canvas.place(&v, 1.0, -START, ROW / 2.0, 1.0);
        }
        let panel = self.panel.clone();
        canvas.on_touch(move |c, t| {
            let Some(p) = panel.upgrade() else { return false };
            match t {
                Touch::Move { x, y, .. } => {
                    let over = (0.0..c.width()).contains(&x) && (0.0..ROW).contains(&y);
                    if over || p.chosen.get() == Some(at) {
                        p.choose(over.then_some(at));
                    }
                    true
                }
                Touch::Leave => {
                    if p.chosen.get() == Some(at) {
                        p.choose(None);
                    }
                    true
                }
                Touch::Button(0, true) => {
                    p.choose(Some(at));
                    true
                }
                // Whoever leaves the row before letting go has changed their mind.
                Touch::Button(0, false) => {
                    if p.chosen.get() == Some(at) {
                        p.run(at);
                    }
                    true
                }
                _ => false,
            }
        });
        let v = canvas.view();
        self.entries.push(Entry {
            #[cfg(debug_assertions)]
            title,
            key,
            canvas,
            what,
            inside,
        });
        v
    }
}

fn line() -> View {
    let b = NSBox::new(mtm());
    b.setBoxType(NSBoxType::Separator);
    padded(View(Retained::into_super(b)), START, 5.0)
}

struct FrameIvars {
    panel: RefCell<Weak<Panel>>,
}

define_class!(
    // SAFETY: NSPanel may be subclassed, and the class does not implement Drop.
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouPanel"]
    #[ivars = FrameIvars]
    struct Frame;

    // SAFETY: the signatures are the ones of NSWindow and NSResponder.
    impl Frame {
        /// A window without a title bar has no keyboard otherwise.
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }

        #[unsafe(method(resignKeyWindow))]
        fn resign_key(&self) {
            // SAFETY: passes the call on with the same signature.
            let () = unsafe { msg_send![super(self), resignKeyWindow] };
            guard((), || self.panel().iter().for_each(|p| p.leave()));
        }

        /// Clicks that no row used. Those in the shadow are meant for what is behind it.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            let (p, size) = (e.locationInWindow(), self.frame().size);
            let inside = |at: f64, length: f64| (SHADOW..length - SHADOW).contains(&at);
            if !inside(p.x, size.width) || !inside(p.y, size.height) {
                guard((), || self.panel().iter().for_each(|p| p.leave()));
            }
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            guard((), || self.panel().iter().for_each(|p| p.typed(e.keyCode())));
        }

        #[unsafe(method(performKeyEquivalent:))]
        fn key_equivalent(&self, e: &NSEvent) -> bool {
            let used = guard(false, || {
                let command = e.modifierFlags().contains(NSEventModifierFlags::Command);
                let key = e.charactersIgnoringModifiers().filter(|_| command).map(|k| k.to_string());
                key.is_some_and(|k| self.panel().is_some_and(|p| p.shortcut(&k)))
            });
            // SAFETY: passes the call on with the same signature.
            used || unsafe { msg_send![super(self), performKeyEquivalent: e] }
        }
    }
);

impl Frame {
    fn panel(&self) -> Option<Rc<Panel>> {
        self.ivars().panel.borrow().upgrade()
    }
}

/// What the icon opens. Made anew each time.
struct Panel {
    window: Retained<Frame>,
    content: View,
    width: f64,
    /// Where its upper left corner is.
    corner: Cell<(f64, f64)>,
    head: Head,
    entries: Vec<Entry>,
    /// The row with the highlight.
    chosen: Rc<Cell<Option<usize>>>,
    /// Called once, when it should go away.
    on_leave: RefCell<Option<Box<dyn FnOnce()>>>,
}

impl Panel {
    fn new(shared: &Shared, on_leave: impl FnOnce() + 'static) -> Rc<Self> {
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH.0, 100.0));
        // It takes the keyboard without bringing mou to the front.
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let window = Frame::alloc(mtm()).set_ivars(FrameIvars { panel: RefCell::new(Weak::new()) });
        let buffered = NSBackingStoreType::Buffered;
        // SAFETY: the values describe a panel without a frame, and NSPanel's `init` has this signature.
        let window: Retained<Frame> = unsafe {
            msg_send![super(window), initWithContentRect: rect, styleMask: style, backing: buffered, defer: false]
        };
        // SAFETY: the window is kept by this struct, so it must not free itself when it closes.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        // That of a window would follow its frame and not the glass.
        window.setHasShadow(false);
        window.setHidesOnDeactivate(false);
        window.setRestorable(false);
        window.setLevel(NSPopUpMenuWindowLevel);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        window.setAccessibilityLabel(Some(&ns("mou")));

        let (head, top) = Head::new(shared.state.clone(), shared.run.clone());
        let items = (shared.build)();
        let panel = Rc::new_cyclic(|me| {
            let chosen = Rc::new(Cell::new(None));
            let mut rows =
                Rows { entries: Vec::new(), chosen: chosen.clone(), panel: me.clone(), width: 0.0 };
            let mut views = vec![top];
            views.extend(rows.views(items, None));
            let width = (rows.width + 2.0 * EDGE).clamp(WIDTH.0, WIDTH.1);
            let content = padded(sections(0.0, views), EDGE, EDGE).width(width);
            window.ivars().panel.replace(me.clone());
            Self {
                window,
                content,
                width,
                corner: Cell::new((0.0, 0.0)),
                head,
                entries: rows.entries,
                chosen,
                on_leave: RefCell::new(Some(Box::new(on_leave))),
            }
        });
        // The glass of the system: it takes on what is behind it, follows the setting for how clear glass is, and
        // becomes solid with "Reduce transparency". The clear style lets text behind it through, which nobody can read.
        let glass = NSGlassEffectView::new(mtm());
        glass.setCornerRadius(RADIUS);
        // In a view that is larger for a moment while the panel changes its height.
        let holder = super::window::flipped();
        panel.content.0.setTranslatesAutoresizingMaskIntoConstraints(false);
        holder.addSubview(&panel.content.0);
        for c in [
            panel.content.0.topAnchor().constraintEqualToAnchor(&holder.topAnchor()),
            panel.content.0.leadingAnchor().constraintEqualToAnchor(&holder.leadingAnchor()),
        ] {
            c.setActive(true);
        }
        glass.setContentView(Some(&holder));
        let around = objc2_app_kit::NSView::new(mtm());
        let e = NSEdgeInsets { top: SHADOW, left: SHADOW, bottom: SHADOW, right: SHADOW };
        super::layout::pin(&around, &glass, e, true);
        panel.window.setContentView(Some(&around));
        panel
    }

    /// Opens below the icon, or as far to the left as it takes to fit on the display.
    fn show(&self, icon: NSRect) {
        let middle = icon.origin.x + icon.size.width / 2.0;
        let edge = NSScreen::screens(mtm())
            .iter()
            .map(|s| s.frame())
            .find(|f| (f.origin.x..f.origin.x + f.size.width).contains(&middle))
            .map_or(f64::INFINITY, |f| f.origin.x + f.size.width);
        self.corner.set((icon.origin.x.min(edge - self.width - 8.0), icon.origin.y - 5.0));
        self.fit();
        self.window.makeKeyAndOrderFront(None);
    }

    /// As high as its rows, with the upper edge where it was.
    fn fit(&self) {
        let height = self.content.0.fittingSize().height;
        let (x, top) = self.corner.get();
        let at = NSPoint::new(x - SHADOW, top - height - SHADOW);
        let size = NSSize::new(self.width + 2.0 * SHADOW, height + 2.0 * SHADOW);
        self.window.setFrame_display(NSRect::new(at, size), true);
    }

    /// Lets the menu bar know that it is over, which closes the panel.
    fn leave(&self) {
        let f = self.on_leave.take();
        if let Some(f) = f {
            f();
        }
    }

    fn close(&self, animated: bool) {
        self.on_leave.take();
        self.window.setIgnoresMouseEvents(true);
        let w = self.window.clone();
        if !animated || !animation_allowed() {
            return w.orderOut(None);
        }
        let fade = w.clone();
        let changes = block2::RcBlock::new(move |c: std::ptr::NonNull<NSAnimationContext>| {
            // SAFETY: AppKit passes a valid context.
            unsafe { c.as_ref() }.setDuration(0.15);
            fade.animator().setAlphaValue(0.0);
        });
        let done = block2::RcBlock::new(move || w.orderOut(None));
        NSAnimationContext::runAnimationGroup_completionHandler(&changes, Some(&done));
    }

    fn choose(&self, new: Option<usize>) {
        let new = new.filter(|i| self.entries.get(*i).is_some_and(|e| !matches!(e.what, What::Nothing)));
        let old = self.chosen.replace(new);
        if old != new {
            for e in [old, new].into_iter().flatten().filter_map(|i| self.entries.get(i)) {
                e.canvas.redraw();
            }
        }
    }

    fn run(&self, at: usize) {
        match self.entries.get(at).map(|e| &e.what) {
            Some(What::Run(f)) => {
                let f = f.clone();
                // Gone first, because what comes next may open a window or a question.
                self.leave();
                f();
            }
            Some(What::Unfold { rows, .. }) => self.unfold(at, rows.0.isHidden()),
            Some(What::Nothing) | None => {}
        }
    }

    fn unfold(&self, at: usize, open: bool) {
        let Some(What::Unfold { rows, arrow }) = self.entries.get(at).map(|e| &e.what) else { return };
        if rows.0.isHidden() != open {
            return;
        }
        rows.0.setHidden(!open);
        arrow.set(if open { "chevron.down" } else { "chevron.right" });
        self.fit();
        if open {
            rows.appear();
        }
    }

    /// Whether a row can be seen and used.
    fn is_usable(&self, e: &Entry) -> bool {
        let hidden = e.inside.and_then(|i| self.entries.get(i)).is_some_and(|above| match &above.what {
            What::Unfold { rows, .. } => rows.0.isHidden(),
            _ => false,
        });
        !hidden && !matches!(e.what, What::Nothing)
    }

    fn typed(&self, code: u16) {
        let all = || (0..self.entries.len()).filter(|i| self.is_usable(&self.entries[*i]));
        let now = self.chosen.get();
        match code {
            // Down and up, and around at the ends.
            125 => self.choose(all().find(|i| now.is_none_or(|n| *i > n)).or_else(|| all().next())),
            126 => self.choose(all().rfind(|i| now.is_none_or(|n| *i < n)).or_else(|| all().next_back())),
            // Right and left.
            124 => now.iter().for_each(|n| self.unfold(*n, true)),
            123 => {
                if let Some(n) = now {
                    let above = self.entries[n].inside.unwrap_or(n);
                    self.unfold(above, false);
                    self.choose(Some(above));
                }
            }
            // Return, Enter, and the space bar.
            36 | 76 | 49 => now.iter().for_each(|n| self.run(*n)),
            // Escape.
            53 => self.leave(),
            _ => {}
        }
    }

    #[cfg(debug_assertions)]
    fn look(&self, dark: bool) {
        use objc2_app_kit::{
            NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
        };
        // SAFETY: reads constants of the framework.
        let name = unsafe { if dark { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } };
        self.window.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
    }

    fn shortcut(&self, key: &str) -> bool {
        let known = |e: &Entry| !e.key.is_empty() && e.key == key && self.is_usable(e);
        let at = self.entries.iter().position(known);
        at.iter().for_each(|i| self.run(*i));
        at.is_some()
    }
}

type State = Rc<dyn Fn() -> (String, Option<bool>)>;

struct Shared {
    me: Weak<Self>,
    state: State,
    run: Rc<dyn Fn(bool)>,
    build: Box<dyn Fn() -> Vec<Item>>,
    panel: RefCell<Option<Rc<Panel>>>,
    /// Sees clicks outside of mou while the panel is open.
    watch: RefCell<Option<Retained<AnyObject>>>,
    /// Closes the panel after such a click. Never from inside of what noticed it, because closing takes that away.
    soon: Timer,
}

impl Shared {
    fn open(&self, icon: NSRect, on_leave: impl FnOnce() + 'static) {
        self.close(false);
        // What is being typed belongs to what was there before.
        commit_typing(NSApplication::sharedApplication(mtm()).keyWindow());
        let p = Panel::new(self, on_leave);
        self.panel.replace(Some(p.clone()));
        p.show(icon);
        self.watch(icon);
    }

    /// The keyboard tells when another window is used, but not when the menu bar is: neither a menu there nor a second click on
    /// the icon takes it away, and macOS says nothing about them.
    fn watch(&self, icon: NSRect) {
        let me = self.me.clone();
        // The panel opens while the button is still down. Letting go of that first click must not count as a second one.
        let pressed = Cell::new(false);
        let seen = block2::RcBlock::new(move |e: std::ptr::NonNull<NSEvent>| {
            guard((), || {
                let Some(me) = me.upgrade() else { return };
                // SAFETY: AppKit passes a valid event.
                let kind = unsafe { e.as_ref() }.r#type();
                let at = NSEvent::mouseLocation();
                let on = |from: f64, length: f64, at: f64| (from..=from + length).contains(&at);
                let (o, size) = (icon.origin, icon.size);
                let on_icon = on(o.x, size.width, at.x) && on(o.y, size.height, at.y);
                if kind == NSEventType::LeftMouseUp {
                    if pressed.take() && on_icon {
                        // The menu bar has to see this click first. With the panel already gone, it would open it again.
                        me.soon.set(Some(time::now() + 100 * MS));
                    }
                } else if on_icon {
                    pressed.set(kind == NSEventType::LeftMouseDown);
                } else {
                    me.soon.set(Some(time::now()));
                }
            });
        });
        let kinds = NSEventMask::LeftMouseDown | NSEventMask::LeftMouseUp | NSEventMask::RightMouseDown;
        self.watch.replace(NSEvent::addGlobalMonitorForEventsMatchingMask_handler(kinds, &seen));
    }

    fn close(&self, animated: bool) {
        self.soon.set(None);
        if let Some(w) = self.watch.take() {
            // SAFETY: AppKit made this object for exactly this, and it is given back once.
            unsafe { NSEvent::removeMonitor(&w) };
        }
        let p = self.panel.take();
        if let Some(p) = p {
            p.close(animated);
        }
    }
}

struct Ivars {
    shared: Rc<Shared>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouStatusDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    // SAFETY: NSObjectProtocol has no rules to follow.
    unsafe impl NSObjectProtocol for Delegate {}

    // The protocol NSStatusItemExpandedInterfaceDelegate is new in macOS 27 and not yet in the bindings.
    // SAFETY: the methods have the signatures of that protocol.
    impl Delegate {
        #[unsafe(method(statusItem:didBeginExpandedInterfaceSession:))]
        fn began(&self, item: &NSStatusItem, session: &AnyObject) {
            guard((), || {
                let Some(w) = item.button(mtm()).and_then(|b| b.window()) else { return };
                // The item keeps the session as long as it lasts. After that, there is nothing to end.
                let session = WeakObject::new(session);
                self.ivars().shared.open(w.frame(), move || {
                    if let Some(s) = session.load() {
                        // SAFETY: the method of the session has no arguments and returns nothing.
                        let () = unsafe { msg_send![&*s, cancel] };
                    }
                });
            });
        }

        #[unsafe(method(statusItemDidEndExpandedInterfaceSession:animated:))]
        fn ended(&self, _: &NSStatusItem, animated: bool) {
            guard((), || self.ivars().shared.close(animated));
        }
    }
);

/// The icon in the menu bar.
pub struct StatusMenu {
    shared: Rc<Shared>,
    delegate: Retained<Delegate>,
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
    /// `state` is the line below the name and whether the switch is on, or `None` where a switch cannot help. `run`
    /// gets the new state of the switch. `build` is called each time the panel opens. The icon appears with the first state.
    pub fn new(
        state: impl Fn() -> (String, Option<bool>) + 'static,
        run: impl Fn(bool) + 'static,
        build: impl Fn() -> Vec<Item> + 'static,
    ) -> Self {
        let shared = Rc::new_cyclic(|me: &Weak<Shared>| Shared {
            me: me.clone(),
            state: Rc::new(state),
            run: Rc::new(run),
            build: Box::new(build),
            panel: RefCell::new(None),
            watch: RefCell::new(None),
            soon: {
                let me = me.clone();
                Timer::new(move || {
                    let p = me.upgrade().and_then(|s| s.panel.borrow().clone());
                    if let Some(p) = p {
                        p.leave();
                    }
                })
            },
        });
        let d = Delegate::alloc(mtm()).set_ivars(Ivars { shared: shared.clone() });
        // SAFETY: NSObject's `init` has this signature.
        let delegate: Retained<Delegate> = unsafe { msg_send![super(d), init] };
        Self { shared, delegate, item: RefCell::new(None) }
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
            // SAFETY: the property takes an object with the two methods above and does not keep it; this struct does.
            let () = unsafe { msg_send![&*item, setExpandedInterfaceDelegate: &*self.delegate] };
            self.item.replace(Some(item));
        } else if let Some(item) = self.item.take() {
            self.shared.close(false);
            bar.removeStatusItem(&item);
        }
    }

    /// The mark, what VoiceOver says for it, and the switch of the panel if it is open.
    pub fn set_state(&self, active: bool, description: &str) {
        if let Some(b) = self.item.borrow().as_ref().and_then(|i| i.button(mtm())) {
            b.setImage(Some(&symbol(active)));
            b.setAccessibilityLabel(Some(&ns(description)));
            b.setToolTip(Some(&ns(description)));
        }
        let p = self.shared.panel.borrow().clone();
        if let Some(p) = p {
            p.head.update();
        }
    }

    /// Starts what a click on the icon does. The click itself belongs to the menu bar, which is another process.
    #[cfg(debug_assertions)]
    pub fn click_icon(&self) {
        // A window that was just closed still gives the keyboard back.
        live();
        crate::runloop::tidily(|| {
            let request = objc2::sel!(_requestExpandedInterfaceSession);
            let item = self.item.borrow().clone();
            // SAFETY: a private method without arguments and result. It is asked for first, and only checks use it.
            unsafe {
                if let Some(i) = item.filter(|i| msg_send![&**i, respondsToSelector: request]) {
                    let () = msg_send![&*i, _requestExpandedInterfaceSession];
                }
            }
            live();
        });
    }

    /// Opens the panel with its icon and leaves it open for some seconds.
    #[cfg(debug_assertions)]
    pub fn hold(&self, dark: bool) {
        self.click_icon();
        let p = self.shared.panel.borrow().clone();
        if let Some(p) = p {
            p.look(dark);
            let f = p.window.frame();
            println!("{} {} {} {}", f.origin.x, f.origin.y, f.size.width, f.size.height - SHADOW);
            (0..3).for_each(|_| super::window::settle());
        }
        self.shared.close(false);
    }

    /// Whether the panel is open below the icon and has the keyboard.
    #[cfg(debug_assertions)]
    pub fn is_open(&self) -> bool {
        crate::runloop::tidily(|| {
            let p = self.shared.panel.borrow().clone();
            let icon = self.item.borrow().as_ref().and_then(|i| i.button(mtm())).and_then(|b| b.window());
            p.zip(icon).is_some_and(|(p, icon)| {
                let (f, i) = (p.window.frame(), icon.frame());
                let gap = i.origin.y - (f.origin.y + f.size.height - SHADOW);
                p.window.isVisible() && p.window.isKeyWindow() && (0.0..10.0).contains(&gap)
            })
        })
    }

    /// Whether there is no panel at all.
    #[cfg(debug_assertions)]
    pub fn is_closed(&self) -> bool {
        self.shared.panel.borrow().is_none()
    }

    /// How many windows of panels are still there after opening and closing it this many times. AppKit keeps the last one that
    /// had the keyboard.
    #[cfg(debug_assertions)]
    pub fn left_after(&self, times: usize) -> usize {
        for _ in 0..times {
            let _ = self.choose(&[]);
        }
        live();
        crate::runloop::tidily(|| {
            let all = NSApplication::sharedApplication(mtm()).windows();
            all.iter().filter(|w| w.downcast_ref::<Frame>().is_some()).count()
        })
    }

    /// Presses a key on the panel, by its code. Returns the title of the row that has the highlight then.
    #[cfg(debug_assertions)]
    pub fn press(&self, code: u16) -> Option<String> {
        crate::runloop::tidily(|| self.press_now(code))
    }

    #[cfg(debug_assertions)]
    fn press_now(&self, code: u16) -> Option<String> {
        let p = self.shared.panel.borrow().clone()?;
        let none = NSEventModifierFlags::empty();
        let kind = objc2_app_kit::NSEventType::KeyDown;
        let e = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            kind, NSPoint::new(0.0, 0.0), none, 0.0, p.window.windowNumber(), None, &ns(""), &ns(""), false, code,
        )?;
        p.window.sendEvent(&e);
        p.chosen.get().map(|i| p.entries[i].title.clone())
    }

    /// Chooses rows by their titles, one after the other, as a click does. Returns all titles if one is not there.
    #[cfg(debug_assertions)]
    pub fn choose(&self, path: &[&str]) -> Result<(), Vec<String>> {
        crate::runloop::tidily(|| self.choose_now(path))
    }

    #[cfg(debug_assertions)]
    fn choose_now(&self, path: &[&str]) -> Result<(), Vec<String>> {
        let at = NSRect::new(NSPoint::new(400.0, 700.0), NSSize::new(30.0, 24.0));
        self.shared.open(at, || ());
        let Some(p) = self.shared.panel.borrow().clone() else { return Err(vec![]) };
        let mut out = Ok(());
        for title in path {
            match p.entries.iter().rposition(|e| e.title == *title && p.is_usable(e)) {
                Some(i) => p.run(i),
                None => out = Err(p.entries.iter().map(|e| e.title.clone()).collect()),
            }
        }
        self.shared.close(false);
        out
    }

    /// Opens the panel and takes a picture of it, with the rows below `unfold` if there are such.
    #[cfg(debug_assertions)]
    pub fn picture(&self, file: &std::path::Path, dark: bool, unfold: Option<&str>) {
        let at = NSRect::new(NSPoint::new(400.0, 700.0), NSSize::new(30.0, 24.0));
        self.shared.open(at, || ());
        let Some(p) = self.shared.panel.borrow().clone() else { return };
        p.look(dark);
        if let Some(i) = p.entries.iter().position(|e| Some(e.title.as_str()) == unfold) {
            p.unfold(i, true);
        }
        p.choose(Some(0));
        super::window::settle();
        super::window::snapshot(&p.window, file);
        self.shared.close(false);
    }
}

/// Goes on like the running app for a moment. News about the keyboard and about which app is in front come as events, and
/// waiting alone does not deliver those.
#[cfg(debug_assertions)]
fn live() {
    use objc2_foundation::{NSDate, NSDefaultRunLoopMode};
    let app = NSApplication::sharedApplication(mtm());
    let end = NSDate::dateWithTimeIntervalSinceNow(1.2);
    loop {
        let more = crate::runloop::tidily(|| {
            let any = objc2_app_kit::NSEventMask::Any;
            // SAFETY: reads a constant of the framework.
            let mode = unsafe { NSDefaultRunLoopMode };
            let e = app.nextEventMatchingMask_untilDate_inMode_dequeue(any, Some(&end), mode, true);
            e.iter().for_each(|e| app.sendEvent(e));
            e.is_some()
        });
        if !more {
            return;
        }
    }
}

impl Drop for StatusMenu {
    fn drop(&mut self) {
        self.show(false);
    }
}
