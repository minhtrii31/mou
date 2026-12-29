//! Labels, buttons, sliders, and other single controls.

use super::{View, attach, commit_typing, mtm, ns, on_action};
use crate::guard::guard;
use crate::keymap::KeyMap;
use block2::RcBlock;
use mou_core::keys::{Combo, Key};
use mou_core::text::t;
use mou_core::types::Mods;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSBezelStyle, NSButton, NSButtonType, NSCellImagePosition, NSColor,
    NSControlBorderShape, NSControlSize, NSControlStateValueOff, NSControlStateValueOn,
    NSControlTextEditingDelegate, NSEvent, NSEventMask, NSEventModifierFlags, NSFont, NSFontTextStyleBody,
    NSFontTextStyleHeadline, NSFontTextStyleSubheadline, NSFontTextStyleTitle2, NSFontWeightRegular,
    NSFontWeightSemibold, NSImage, NSImageSymbolConfiguration, NSImageView, NSLayoutConstraintOrientation,
    NSLineBreakMode, NSPopUpButton, NSProgressIndicator, NSProgressIndicatorStyle, NSScrollView,
    NSSegmentDistribution, NSSegmentedControl, NSSlider, NSSwitch, NSTextField, NSTextFieldDelegate,
    NSTextView, NSTokenField, NSTokenFieldDelegate,
};
use objc2_foundation::{NSDictionary, NSNotification, NSObject, NSObjectProtocol, NSSize, NSString};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

macro_rules! view_of {
    ($($t:ty),*) => {$(
        impl From<&$t> for View {
            fn from(v: &$t) -> Self {
                Self(Retained::into_super(Retained::into_super(v.0.clone())))
            }
        }
        impl From<$t> for View {
            fn from(v: $t) -> Self {
                Self::from(&v)
            }
        }
        impl $t {
            pub fn set_enabled(&self, on: bool) {
                self.0.setEnabled(on);
            }
            pub fn view(&self) -> View {
                self.into()
            }
        }
    )*};
}
view_of!(Label, Slider, TextField, Switch);

fn button_view(b: &Retained<NSButton>) -> View {
    View(Retained::into_super(Retained::into_super(b.clone())))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// The name of what a window or a page shows.
    Title,
    Heading,
    Body,
    /// Smaller and less prominent.
    Note,
    /// A value whose digits all have the same width, so that it does not jump when it changes.
    Number,
    /// Every character has the same width.
    Code,
}

/// The text styles of the system. Only the title is heavier than the style it takes its size from.
pub(super) fn font(style: Style) -> Retained<NSFont> {
    // SAFETY: reads constants of the framework; no options are passed.
    unsafe {
        let of = |s| NSFont::preferredFontForTextStyle_options(s, &NSDictionary::new());
        let body = || of(NSFontTextStyleBody).pointSize();
        match style {
            Style::Title => {
                NSFont::systemFontOfSize_weight(of(NSFontTextStyleTitle2).pointSize(), NSFontWeightSemibold)
            }
            Style::Heading => of(NSFontTextStyleHeadline),
            Style::Body => of(NSFontTextStyleBody),
            Style::Note => of(NSFontTextStyleSubheadline),
            Style::Number => NSFont::monospacedDigitSystemFontOfSize_weight(body(), NSFontWeightRegular),
            Style::Code => NSFont::monospacedSystemFontOfSize_weight(
                of(NSFontTextStyleSubheadline).pointSize(),
                NSFontWeightRegular,
            ),
        }
    }
}

/// A line symbol of the system in one size and the regular weight.
pub(super) fn symbol_image(name: &str, size: f64) -> Option<Retained<NSImage>> {
    // SAFETY: reads a constant of the framework.
    let c =
        NSImageSymbolConfiguration::configurationWithPointSize_weight(size, unsafe { NSFontWeightRegular });
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(name), None)?
        .imageWithSymbolConfiguration(&c)
}

define_class!(
    // SAFETY: NSTextField may be subclassed, and the class does not implement Drop.
    #[unsafe(super(NSTextField))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouLabel"]
    struct WrappingLabel;

    impl WrappingLabel {
        // A text only knows its height when it knows its width, so the width it gets decides where it wraps.
        // SAFETY: the signature is the one of NSView's method.
        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            // SAFETY: passes the call on with the same signature.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            // The cell keeps this much free at the sides when it draws, but not when it measures. A text that just fits
            // would lose its last line.
            let width = size.width - 4.0;
            if self.maximumNumberOfLines() != 1 && (self.preferredMaxLayoutWidth() - width).abs() > 0.5 {
                self.setPreferredMaxLayoutWidth(width);
            }
        }
    }
);

#[derive(Clone)]
pub struct Label(pub(super) Retained<NSTextField>);

impl Label {
    pub fn new(text: &str, style: Style) -> Self {
        // SAFETY: NSTextField's `init` has this signature.
        let l: Retained<WrappingLabel> = unsafe { msg_send![WrappingLabel::alloc(mtm()), init] };
        let l: Retained<NSTextField> = Retained::into_super(l);
        l.setStringValue(&ns(text));
        l.setEditable(false);
        l.setSelectable(false);
        l.setBezeled(false);
        l.setDrawsBackground(false);
        l.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
        l.setContentHuggingPriority_forOrientation(240.0, NSLayoutConstraintOrientation::Horizontal);
        l.setContentCompressionResistancePriority_forOrientation(
            240.0,
            NSLayoutConstraintOrientation::Horizontal,
        );
        l.setFont(Some(&font(style)));
        if style == Style::Note {
            l.setTextColor(Some(&NSColor::secondaryLabelColor()));
        }
        Self(l)
    }

    /// Stays on one line and is cut off at the end if there is no room.
    #[must_use]
    pub fn single_line(self) -> Self {
        self.0.setMaximumNumberOfLines(1);
        self.0.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        if let Some(c) = self.0.cell() {
            c.setWraps(false);
        }
        self.0.setContentCompressionResistancePriority_forOrientation(
            200.0,
            NSLayoutConstraintOrientation::Horizontal,
        );
        self
    }

    /// Wraps, but is cut off after some lines.
    #[must_use]
    pub fn max_lines(self, n: isize) -> Self {
        self.0.setMaximumNumberOfLines(n);
        self
    }

    /// Stays on one line and always gets the room it needs.
    #[must_use]
    pub fn unbroken(self) -> Self {
        let l = self.single_line();
        l.0.setContentCompressionResistancePriority_forOrientation(
            1000.0,
            NSLayoutConstraintOrientation::Horizontal,
        );
        l
    }

    /// Wraps at this width.
    #[must_use]
    pub fn wrap(self, width: f64) -> Self {
        self.0.setPreferredMaxLayoutWidth(width);
        self.0.widthAnchor().constraintLessThanOrEqualToConstant(width).setActive(true);
        self
    }

    /// The text can be selected and copied.
    #[must_use]
    pub fn selectable(self) -> Self {
        self.0.setSelectable(true);
        self
    }

    /// In the color for less important text.
    #[must_use]
    pub fn subdued(self) -> Self {
        self.0.setTextColor(Some(&NSColor::secondaryLabelColor()));
        self
    }

    #[must_use]
    pub fn centered(self) -> Self {
        self.0.setAlignment(objc2_app_kit::NSTextAlignment::Center);
        self
    }

    pub fn set(&self, text: &str) {
        if self.0.stringValue().to_string() != text {
            self.0.setStringValue(&ns(text));
        }
    }
}

/// A line symbol in the accent color that can change, with the movement the system has for that.
#[derive(Clone)]
pub struct Symbol(Retained<NSImageView>, Rc<RefCell<String>>, f64);

impl Symbol {
    pub fn new(name: &str, size: f64) -> Self {
        let v = NSImageView::new(mtm());
        v.setAccessibilityElement(false);
        let s = Self(v, Rc::default(), size);
        s.tint(super::Ink::Accent);
        s.set(name);
        s
    }

    pub fn set(&self, name: &str) {
        if *self.1.borrow() == name {
            return;
        }
        let first = self.1.replace(name.into()).is_empty();
        let Some(i) = symbol_image(name, self.2) else { return };
        if !first && super::changes_move() && self.0.window().is_some_and(|w| w.isVisible()) {
            crate::symbols::replace(&self.0, &i);
        } else {
            self.0.setImage(Some(&i));
        }
    }

    pub fn tint(&self, ink: super::Ink) {
        self.0.setContentTintColor(Some(&ink.color()));
    }

    pub fn view(&self) -> View {
        View(Retained::into_super(Retained::into_super(self.0.clone())))
    }
}

/// Turns while something takes its time.
#[derive(Clone)]
pub struct Spinner(Retained<NSProgressIndicator>);

impl Default for Spinner {
    fn default() -> Self {
        Self::new()
    }
}

impl Spinner {
    pub fn new() -> Self {
        let p = NSProgressIndicator::new(mtm());
        p.setStyle(NSProgressIndicatorStyle::Spinning);
        p.setControlSize(NSControlSize::Small);
        p.setHidden(true);
        // The text next to it says the same.
        p.setAccessibilityElement(false);
        Self(p)
    }

    pub fn spin(&self, on: bool) {
        self.0.setHidden(!on);
        // SAFETY: a sender is optional.
        unsafe { if on { self.0.startAnimation(None) } else { self.0.stopAnimation(None) } }
    }

    pub fn view(&self) -> View {
        View(Retained::into_super(self.0.clone()))
    }
}

/// The icon of this app.
pub fn app_icon(size: f64) -> View {
    let v = NSImageView::new(mtm());
    v.setImage(objc2_app_kit::NSApplication::sharedApplication(mtm()).applicationIconImage().as_deref());
    v.setAccessibilityElement(false);
    let v = View(Retained::into_super(Retained::into_super(v)));
    v.width(size).height(size)
}

/// Uses a picture file as the icon of this program, for one that is not an app. Nothing happens if it cannot be read.
pub fn use_icon(file: &std::path::Path) {
    let Ok(data) = std::fs::read(file) else { return };
    let data = objc2_foundation::NSData::with_bytes(&data);
    if let Some(i) = NSImage::initWithData(NSImage::alloc(), &data) {
        // SAFETY: a valid image, on the main thread.
        unsafe { objc2_app_kit::NSApplication::sharedApplication(mtm()).setApplicationIconImage(Some(&i)) };
    }
}

/// A line symbol in the accent color, next to a text that says the same.
pub fn mark(symbol: &str, size: f64) -> View {
    Symbol::new(symbol, size).view()
}

#[derive(Clone)]
pub struct Button(Retained<NSButton>);

/// Like [`on_action`], but a text that is being typed comes first.
fn on_click_of(b: &Retained<NSButton>, on_click: impl Fn() + 'static) {
    let me = objc2::rc::Weak::from_retained(b);
    on_action(b, move || {
        commit_typing(me.load().and_then(|b| b.window()));
        on_click();
    });
}

impl Button {
    #[cfg(any(debug_assertions, feature = "update-test"))]
    pub(super) fn raw(&self) -> &Retained<NSButton> {
        &self.0
    }

    pub fn new(title: &str, on_click: impl Fn() + 'static) -> Self {
        let b = NSButton::new(mtm());
        b.setTitle(&ns(title));
        b.setBezelStyle(NSBezelStyle::Push);
        b.setBorderShape(NSControlBorderShape::Capsule);
        on_click_of(&b, on_click);
        Self(b)
    }

    /// Only a symbol. `name` is what VoiceOver says and what the tool tip shows.
    pub fn symbol(symbol: &str, name: &str, on_click: impl Fn() + 'static) -> Self {
        let b = NSButton::new(mtm());
        b.setTitle(&ns(""));
        b.setBezelStyle(NSBezelStyle::Push);
        b.setBorderShape(NSControlBorderShape::Circle);
        // A little smaller than usual, so that tall symbols stay inside of the circle, too.
        b.setImage(symbol_image(symbol, 11.5).as_deref());
        b.setImagePosition(NSCellImagePosition::ImageOnly);
        b.setAccessibilityLabel(Some(&ns(name)));
        b.setToolTip(Some(&ns(name)));
        on_click_of(&b, on_click);
        Self(b)
    }

    /// The button that Return presses.
    #[must_use]
    pub fn default(self) -> Self {
        self.0.setKeyEquivalent(&ns("\r"));
        self
    }

    /// The button that Escape presses.
    #[must_use]
    pub fn cancel(self) -> Self {
        self.0.setKeyEquivalent(&ns("\u{1b}"));
        self
    }

    /// A symbol in front of the title.
    #[must_use]
    pub fn with_symbol(self, symbol: &str) -> Self {
        self.0.setImage(
            NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(symbol), None).as_deref(),
        );
        self.0.setImagePosition(NSCellImagePosition::ImageLeading);
        let title = self.0.title().to_string();
        self.set_title(&title);
        self
    }

    /// Without a frame, and less prominent than the text next to it.
    #[must_use]
    pub fn quiet(self) -> Self {
        self.0.setBordered(false);
        self.0.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        self
    }

    pub fn set_title(&self, t: &str) {
        if self.0.image().is_some() {
            // AppKit puts the symbol right at the first letter. VoiceOver gets the title without the gap.
            self.0.setTitle(&ns(&format!(" {t}")));
            self.0.setAccessibilityLabel(Some(&ns(t)));
        } else {
            self.0.setTitle(&ns(t));
        }
    }

    pub fn set_name(&self, t: &str) {
        self.0.setAccessibilityLabel(Some(&ns(t)));
        self.0.setToolTip(Some(&ns(t)));
    }

    pub fn set_enabled(&self, on: bool) {
        self.0.setEnabled(on);
    }

    pub fn view(&self) -> View {
        button_view(&self.0)
    }
}

impl From<Button> for View {
    fn from(b: Button) -> Self {
        b.view()
    }
}

#[derive(Clone)]
pub struct Checkbox(Retained<NSButton>);

impl Checkbox {
    #[cfg(feature = "update-test")]
    pub(super) fn raw(&self) -> &Retained<NSButton> {
        &self.0
    }

    pub fn new(title: &str, on_change: impl Fn(bool) + 'static) -> Self {
        let b = NSButton::new(mtm());
        b.setButtonType(NSButtonType::Switch);
        b.setTitle(&ns(title));
        let me = objc2::rc::Weak::from_retained(&b);
        on_action(&b, move || {
            if let Some(b) = me.load() {
                let state = b.state();
                commit_typing(b.window());
                b.setState(state);
                on_change(state == NSControlStateValueOn);
            }
        });
        Self(b)
    }

    pub fn set(&self, on: bool) {
        self.0.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
    }

    pub fn is_on(&self) -> bool {
        self.0.state() == NSControlStateValueOn
    }

    pub fn set_enabled(&self, on: bool) {
        self.0.setEnabled(on);
    }

    pub fn view(&self) -> View {
        button_view(&self.0)
    }
}

impl From<Checkbox> for View {
    fn from(b: Checkbox) -> Self {
        b.view()
    }
}

/// The small button that shows or hides more rows.
#[derive(Clone)]
pub struct Disclosure(Retained<NSButton>);

impl Disclosure {
    pub fn new(name: &str, on_change: impl Fn(bool) + 'static) -> Self {
        let b = NSButton::new(mtm());
        b.setBezelStyle(NSBezelStyle::PushDisclosure);
        b.setButtonType(NSButtonType::PushOnPushOff);
        b.setTitle(&ns(""));
        b.setAccessibilityLabel(Some(&ns(name)));
        let me = objc2::rc::Weak::from_retained(&b);
        on_action(&b, move || {
            if let Some(b) = me.load() {
                on_change(b.state() == NSControlStateValueOn);
            }
        });
        Self(b)
    }

    #[cfg(debug_assertions)]
    pub(super) fn raw(&self) -> &NSButton {
        &self.0
    }

    pub fn set(&self, open: bool) {
        self.0.setState(if open { NSControlStateValueOn } else { NSControlStateValueOff });
    }

    pub fn view(&self) -> View {
        button_view(&self.0)
    }
}

/// An on/off switch without a title of its own.
#[derive(Clone)]
pub struct Switch(Retained<NSSwitch>);

impl Switch {
    pub fn new(name: &str, on_change: impl Fn(bool) + 'static) -> Self {
        let s = NSSwitch::new(mtm());
        s.setControlSize(NSControlSize::Small);
        s.setAccessibilityLabel(Some(&ns(name)));
        let me = objc2::rc::Weak::from_retained(&s);
        on_action(&s, move || {
            if let Some(s) = me.load() {
                let state = s.state();
                commit_typing(s.window());
                s.setState(state);
                on_change(state == NSControlStateValueOn);
            }
        });
        Self(s)
    }

    pub fn set(&self, on: bool) {
        self.0.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
    }

    pub fn is_on(&self) -> bool {
        self.0.state() == NSControlStateValueOn
    }
}

#[derive(Clone)]
pub struct Slider(Retained<NSSlider>);

impl Slider {
    /// Reports every value while it is being dragged.
    pub fn new(name: &str, min: f64, max: f64, on_change: impl Fn(f64) + 'static) -> Self {
        let s = NSSlider::new(mtm());
        s.setMinValue(min);
        s.setMaxValue(max);
        s.setContinuous(true);
        s.setAccessibilityLabel(Some(&ns(name)));
        s.widthAnchor().constraintEqualToConstant(170.0).setActive(true);
        let me = objc2::rc::Weak::from_retained(&s);
        on_action(&s, move || {
            if let Some(s) = me.load() {
                let value = s.doubleValue();
                commit_typing(s.window());
                s.setDoubleValue(value);
                on_change(value);
            }
        });
        Self(s)
    }

    pub fn set(&self, v: f64) {
        if (self.0.doubleValue() - v).abs() > 1e-9 {
            self.0.setDoubleValue(v);
        }
    }

    pub fn set_range(&self, min: f64, max: f64) {
        self.0.setMinValue(min);
        self.0.setMaxValue(max);
    }

    /// What VoiceOver says instead of the plain number.
    pub fn set_spoken(&self, text: &str) {
        self.0.setAccessibilityValueDescription(Some(&ns(text)));
    }
}

/// A few choices next to each other.
#[derive(Clone)]
pub struct Segments(Retained<NSSegmentedControl>);

impl Segments {
    pub fn new<S: AsRef<str>>(name: &str, items: &[S], on_change: impl Fn(usize) + 'static) -> Self {
        let s = NSSegmentedControl::new(mtm());
        s.setSegmentCount(items.len() as isize);
        for (i, t) in items.iter().enumerate() {
            s.setLabel_forSegment(&ns(t.as_ref()), i as isize);
        }
        s.setSelectedSegment(0);
        s.setAccessibilityLabel(Some(&ns(name)));
        let me = objc2::rc::Weak::from_retained(&s);
        on_action(&s, move || {
            let Some(s) = me.load() else { return };
            let chosen = s.selectedSegment();
            commit_typing(s.window());
            s.setSelectedSegment(chosen);
            if let Ok(i) = usize::try_from(chosen) {
                on_change(i);
            }
        });
        Self(s)
    }

    /// All choices get the same width, whatever their text.
    pub fn even(self) -> Self {
        self.0.setSegmentDistribution(NSSegmentDistribution::FillEqually);
        self
    }

    pub fn select(&self, i: usize) {
        self.0.setSelectedSegment(i as isize);
    }

    pub fn view(&self) -> View {
        View(Retained::into_super(Retained::into_super(self.0.clone())))
    }
}

#[derive(Clone)]
pub struct Popup(Retained<NSPopUpButton>);

impl Popup {
    pub fn new<S: AsRef<str>>(name: &str, items: &[S], on_change: impl Fn(usize) + 'static) -> Self {
        let p = NSPopUpButton::new(mtm());
        p.setBorderShape(NSControlBorderShape::Capsule);
        p.setAccessibilityLabel(Some(&ns(name)));
        let me = objc2::rc::Weak::from_retained(&p);
        on_action(&p, move || {
            let Some(p) = me.load() else { return };
            let chosen = p.indexOfSelectedItem();
            commit_typing(p.window());
            if let Ok(i) = usize::try_from(chosen) {
                p.selectItemAtIndex(chosen);
                on_change(i);
            }
        });
        let p = Self(p);
        p.set_items(items);
        p
    }

    /// An empty text becomes a separator line, and one that starts with `#` a title for the entries below it.
    /// Both still count as an index.
    pub fn set_items<S: AsRef<str>>(&self, items: &[S]) {
        self.0.removeAllItems();
        let Some(menu) = self.0.menu() else { return };
        for i in items {
            let item = if i.as_ref().is_empty() {
                objc2_app_kit::NSMenuItem::separatorItem(mtm())
            } else if let Some(title) = i.as_ref().strip_prefix('#') {
                objc2_app_kit::NSMenuItem::sectionHeaderWithTitle(&ns(title), mtm())
            } else {
                let m = objc2_app_kit::NSMenuItem::new(mtm());
                m.setTitle(&ns(i.as_ref()));
                m
            };
            menu.addItem(&item);
        }
    }

    /// A picture in front of an entry, and what it is like below its title.
    pub fn describe(&self, i: usize, size: (f64, f64), draw: impl Fn(&super::Painter) + 'static, note: &str) {
        let Some(m) = self.0.itemAtIndex(i as isize) else { return };
        let picture = super::canvas::picture(size.0, size.1, draw);
        // The menu and the button choose the color.
        picture.setTemplate(true);
        super::menu::show_image(&m, &picture);
        m.setSubtitle(Some(&ns(note)));
    }

    pub fn select(&self, i: usize) {
        self.0.selectItemAtIndex(i as isize);
    }

    pub fn is_empty(&self) -> bool {
        self.0.numberOfItems() == 0
    }

    pub fn selected(&self) -> usize {
        usize::try_from(self.0.indexOfSelectedItem()).unwrap_or(0)
    }

    pub fn set_enabled(&self, on: bool) {
        self.0.setEnabled(on);
    }

    pub fn view(&self) -> View {
        View(Retained::into_super(Retained::into_super(Retained::into_super(self.0.clone()))))
    }
}

impl From<Popup> for View {
    fn from(p: Popup) -> Self {
        p.view()
    }
}

type OnText = Box<dyn Fn(&str)>;

struct FieldIvars {
    on_commit: OnText,
    last: RefCell<String>,
    /// The user has typed something that is not committed yet.
    typing: Cell<bool>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouFieldDelegate"]
    #[ivars = FieldIvars]
    struct FieldDelegate;

    // SAFETY: NSObjectProtocol has no rules to follow.
    unsafe impl NSObjectProtocol for FieldDelegate {}

    // SAFETY: the method has the signature of the protocol.
    unsafe impl NSControlTextEditingDelegate for FieldDelegate {
        #[unsafe(method(controlTextDidChange:))]
        fn did_change(&self, _: &NSNotification) {
            self.ivars().typing.set(true);
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn did_end(&self, n: &NSNotification) {
            self.ivars().typing.set(false);
            guard((), || {
                let Some(f) = n.object().and_then(|o| o.downcast::<NSTextField>().ok()) else { return };
                let text = f.stringValue().to_string();
                if *self.ivars().last.borrow() != text {
                    self.ivars().last.replace(text.clone());
                    (self.ivars().on_commit)(&text);
                }
            });
        }
    }

    // SAFETY: the protocol has only optional methods.
    unsafe impl NSTextFieldDelegate for FieldDelegate {}
);

/// One line of text. Reports the text when editing ends, not for every letter.
#[derive(Clone)]
pub struct TextField(Retained<NSTextField>, Retained<FieldDelegate>);

impl TextField {
    pub fn new(name: &str, placeholder: &str, on_commit: impl Fn(&str) + 'static) -> Self {
        let f = NSTextField::new(mtm());
        f.setPlaceholderString(Some(&ns(placeholder)));
        f.setAccessibilityLabel(Some(&ns(name)));
        f.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        f.setContentCompressionResistancePriority_forOrientation(
            1000.0,
            NSLayoutConstraintOrientation::Vertical,
        );
        if let Some(c) = f.cell() {
            c.setScrollable(true);
            c.setWraps(false);
        }
        let d = FieldDelegate::alloc(mtm()).set_ivars(FieldIvars {
            on_commit: Box::new(on_commit),
            last: RefCell::default(),
            typing: Cell::new(false),
        });
        // SAFETY: NSObject's `init` has this signature.
        let d: Retained<FieldDelegate> = unsafe { msg_send![super(d), init] };
        // SAFETY: the delegate implements the protocol, and `attach` keeps it alive.
        unsafe { f.setDelegate(Some(ProtocolObject::from_ref(&*d))) };
        attach(&f, &d);
        Self(f, d)
    }

    /// Shows a text, unless the user is typing one.
    pub fn set(&self, text: &str) {
        if self.1.ivars().typing.get() {
            return;
        }
        self.1.ivars().last.replace(text.to_string());
        if self.0.stringValue().to_string() != text {
            self.0.setStringValue(&ns(text));
        }
    }

    pub fn text(&self) -> String {
        self.0.stringValue().to_string()
    }
}

/// Finds the name for an entry, or the entry for a name.
type Translate = Box<dyn Fn(&str) -> String>;

struct TokenIvars {
    on_commit: Box<dyn Fn(Vec<String>)>,
    title: Translate,
    entry: Translate,
    /// Names to complete with.
    known: Box<dyn Fn() -> Vec<String>>,
    last: RefCell<Vec<String>>,
    typing: Cell<bool>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouTokenDelegate"]
    #[ivars = TokenIvars]
    struct TokenDelegate;

    // SAFETY: NSObjectProtocol has no rules to follow.
    unsafe impl NSObjectProtocol for TokenDelegate {}

    // SAFETY: the methods have the signatures of the protocol.
    unsafe impl NSControlTextEditingDelegate for TokenDelegate {
        #[unsafe(method(controlTextDidChange:))]
        fn did_change(&self, _: &NSNotification) {
            self.ivars().typing.set(true);
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn did_end(&self, n: &NSNotification) {
            let i = self.ivars();
            i.typing.set(false);
            guard((), || {
                let Some(f) = n.object().and_then(|o| o.downcast::<NSTokenField>().ok()) else { return };
                let now = entries(&f);
                if *i.last.borrow() != now {
                    i.last.replace(now.clone());
                    (i.on_commit)(now);
                }
            });
        }
    }

    // SAFETY: the protocol has only optional methods.
    unsafe impl NSTextFieldDelegate for TokenDelegate {}

    // SAFETY: the methods have the signatures of the protocol.
    unsafe impl NSTokenFieldDelegate for TokenDelegate {
        #[unsafe(method_id(tokenField:displayStringForRepresentedObject:))]
        fn title(&self, _: &NSTokenField, o: &AnyObject) -> Option<Retained<NSString>> {
            guard(None, || Some(ns(&(self.ivars().title)(&o.downcast_ref::<NSString>()?.to_string()))))
        }

        #[unsafe(method_id(tokenField:editingStringForRepresentedObject:))]
        fn editing(&self, _: &NSTokenField, o: &AnyObject) -> Option<Retained<NSString>> {
            guard(None, || Some(ns(&o.downcast_ref::<NSString>()?.to_string())))
        }

        #[unsafe(method_id(tokenField:representedObjectForEditingString:))]
        fn entry(&self, _: &NSTokenField, text: &NSString) -> Option<Retained<AnyObject>> {
            guard(None, || {
                let entry = ns(&(self.ivars().entry)(text.to_string().trim()));
                Some(Retained::into_super(Retained::into_super(entry)))
            })
        }

        #[unsafe(method_id(tokenField:completionsForSubstring:indexOfToken:indexOfSelectedItem:))]
        fn completions(
            &self,
            _: &NSTokenField,
            start: &NSString,
            _: isize,
            _: *mut isize,
        ) -> Option<Retained<objc2_foundation::NSArray>> {
            guard(None, || {
                let start = start.to_string().to_lowercase();
                let known = (self.ivars().known)();
                let fits = known.iter().filter(|n| n.to_lowercase().starts_with(&start));
                let fits: Vec<_> = fits.map(|n| ns(n)).collect();
                let all = objc2_foundation::NSArray::from_retained_slice(&fits);
                // SAFETY: an array of strings is an array of objects.
                Some(unsafe { Retained::cast_unchecked(all) })
            })
        }
    }
);

/// The entries of a token field.
fn entries(f: &NSTokenField) -> Vec<String> {
    let Some(all) = f.objectValue().and_then(|o| o.downcast::<objc2_foundation::NSArray>().ok()) else {
        return vec![];
    };
    let texts = all.iter().filter_map(|o| Some(o.downcast_ref::<NSString>()?.to_string()));
    texts.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

/// A list of things that have a name for people and another one for the file, such as apps.
#[derive(Clone)]
pub struct Tokens(Retained<NSTokenField>, Retained<TokenDelegate>);

impl Tokens {
    /// `title` finds the name of an entry, `entry` the entry for a name, and `known` lists names to complete with.
    pub fn new(
        name: &str,
        placeholder: &str,
        width: f64,
        title: impl Fn(&str) -> String + 'static,
        entry: impl Fn(&str) -> String + 'static,
        known: impl Fn() -> Vec<String> + 'static,
        on_commit: impl Fn(Vec<String>) + 'static,
    ) -> Self {
        let f = NSTokenField::new(mtm());
        f.setPlaceholderString(Some(&ns(placeholder)));
        f.setAccessibilityLabel(Some(&ns(name)));
        // Grows with its content instead of hiding a part of it.
        f.setPreferredMaxLayoutWidth(width);
        f.widthAnchor().constraintEqualToConstant(width).setActive(true);
        f.setContentCompressionResistancePriority_forOrientation(
            1000.0,
            NSLayoutConstraintOrientation::Vertical,
        );
        let d = TokenDelegate::alloc(mtm()).set_ivars(TokenIvars {
            on_commit: Box::new(on_commit),
            title: Box::new(title),
            entry: Box::new(entry),
            known: Box::new(known),
            last: RefCell::default(),
            typing: Cell::new(false),
        });
        // SAFETY: NSObject's `init` has this signature.
        let d: Retained<TokenDelegate> = unsafe { msg_send![super(d), init] };
        // SAFETY: the delegate implements the protocol, and `attach` keeps it alive.
        unsafe {
            let of_text: &ProtocolObject<dyn NSTokenFieldDelegate> = ProtocolObject::from_ref(&*d);
            let () = msg_send![&f, setDelegate: of_text];
        }
        attach(&f, &d);
        Self(f, d)
    }

    /// Shows a list, unless the user is typing in it.
    pub fn set(&self, list: &[String]) {
        let i = self.1.ivars();
        if i.typing.get() || (*i.last.borrow() == list && entries(&self.0) == list) {
            return;
        }
        i.last.replace(list.to_vec());
        let all: Vec<_> = list.iter().map(|s| ns(s)).collect();
        let all = objc2_foundation::NSArray::from_retained_slice(&all);
        // SAFETY: a token field accepts an array of strings.
        unsafe { self.0.setObjectValue(Some(&all)) };
        self.0.invalidateIntrinsicContentSize();
    }

    pub fn view(&self) -> View {
        View(Retained::into_super(Retained::into_super(Retained::into_super(self.0.clone()))))
    }
}

/// Text that can be scrolled, selected, and copied, but not changed.
#[derive(Clone)]
pub struct TextArea {
    scroll: Retained<NSScrollView>,
    text: Retained<NSTextView>,
}

impl TextArea {
    pub fn new(name: &str) -> Self {
        let scroll = NSTextView::scrollableTextView(mtm());
        let text = scroll
            .documentView()
            .and_then(|v| v.downcast::<NSTextView>().ok())
            .expect("a scrollable text view contains a text view");
        text.setEditable(false);
        text.setAccessibilityLabel(Some(&ns(name)));
        text.setFont(Some(&font(Style::Code)));
        // With the 6 points around it on a card, the text begins where the other texts on the page do.
        text.setTextContainerInset(NSSize::new(8.0, 6.0));
        // SAFETY: the container belongs to the text view, which is alive.
        if let Some(c) = unsafe { text.textContainer() } {
            c.setLineFragmentPadding(0.0);
        }
        // It stands on a card, which has its own ground and round corners.
        text.setDrawsBackground(false);
        scroll.setDrawsBackground(false);
        Self { scroll, text }
    }

    pub fn set(&self, t: &str) {
        self.set_colored(t, |_| super::Ink::Text);
    }

    /// `ink` gives each line its color.
    pub fn set_colored(&self, t: &str, ink: impl Fn(&str) -> super::Ink) {
        self.text.setString(&ns(t));
        let mut at = 0;
        for line in t.split('\n') {
            let n = line.encode_utf16().count();
            let range = objc2_foundation::NSRange::new(at, n);
            self.text.setTextColor_range(Some(&ink(line).color()), range);
            at += n + 1;
        }
    }

    pub fn view(&self) -> View {
        View(Retained::into_super(self.scroll.clone()))
    }
}

/// A button that records the next keyboard shortcut.
#[derive(Clone)]
pub struct Recorder {
    button: Retained<NSButton>,
    state: Rc<RecorderState>,
}

struct RecorderState {
    monitor: RefCell<Option<Retained<AnyObject>>>,
    shown: RefCell<String>,
    recording: Cell<bool>,
}

fn mods_of(f: NSEventModifierFlags) -> Vec<&'static str> {
    [
        (NSEventModifierFlags::Control, "ctrl"),
        (NSEventModifierFlags::Option, "option"),
        (NSEventModifierFlags::Shift, "shift"),
        (NSEventModifierFlags::Command, "cmd"),
    ]
    .into_iter()
    .filter(|(flag, _)| f.contains(*flag))
    .map(|(_, n)| n)
    .collect()
}

impl RecorderState {
    fn stop(&self, button: &NSButton) {
        self.recording.set(false);
        if let Some(m) = self.monitor.borrow_mut().take() {
            // SAFETY: the monitor was created by NSEvent and is removed once.
            unsafe { NSEvent::removeMonitor(&m) };
        }
        button.setTitle(&ns(&self.shown.borrow()));
    }
}

impl Recorder {
    /// `on_record` gets the new shortcut. With `modifiers_only`, Return after pressing only modifier keys is
    /// not needed: letting them go records them.
    pub fn new(name: &str, on_record: impl Fn(Combo) + 'static) -> Self {
        let state = Rc::new(RecorderState {
            monitor: RefCell::new(None),
            shown: RefCell::new(t("Record Shortcut").into()),
            recording: Cell::new(false),
        });
        let button = NSButton::new(mtm());
        button.setBezelStyle(NSBezelStyle::Push);
        button.setBorderShape(NSControlBorderShape::Capsule);
        button.setAccessibilityLabel(Some(&ns(name)));
        button.widthAnchor().constraintGreaterThanOrEqualToConstant(150.0).setActive(true);
        let on_record = Rc::new(on_record);
        let (weak, st) = (objc2::rc::Weak::from_retained(&button), state.clone());
        on_action(&button, move || {
            let Some(b) = weak.load() else { return };
            commit_typing(b.window());
            if st.recording.get() {
                st.stop(&b);
                return;
            }
            st.recording.set(true);
            b.setTitle(&ns(t("Press keys (Esc cancels)")));
            let (weak, st2, done) = (weak.clone(), Rc::downgrade(&st), on_record.clone());
            let held: RefCell<Vec<&'static str>> = RefCell::default();
            let map = KeyMap::current(mtm());
            let block = RcBlock::new(move |e: std::ptr::NonNull<NSEvent>| -> *mut NSEvent {
                guard(e.as_ptr(), || {
                    // SAFETY: AppKit passes a valid event.
                    let ev = unsafe { e.as_ref() };
                    let (Some(b), Some(st)) = (weak.load(), st2.upgrade()) else { return e.as_ptr() };
                    let mods = mods_of(ev.modifierFlags());
                    let mut names: Vec<String> = mods.iter().map(ToString::to_string).collect();
                    if ev.r#type() == objc2_app_kit::NSEventType::FlagsChanged {
                        // Letting go of modifier keys alone records them.
                        if mods.len() >= held.borrow().len() {
                            held.replace(mods);
                            return e.as_ptr();
                        }
                        names = held.take().iter().map(ToString::to_string).collect();
                    } else {
                        const ESCAPE: u16 = 0x35;
                        if ev.keyCode() == ESCAPE && names.is_empty() {
                            st.stop(&b);
                            return std::ptr::null_mut();
                        }
                        let Some(k) = map.key(ev.keyCode()) else { return std::ptr::null_mut() };
                        names.push(k.def().name.to_string());
                    }
                    if let Ok(c) = names.join("+").parse::<Combo>() {
                        st.stop(&b);
                        done(c);
                    }
                    std::ptr::null_mut()
                })
            });
            let mask = NSEventMask::KeyDown | NSEventMask::FlagsChanged;
            // SAFETY: the block has the right signature; it runs on the main thread only.
            let m = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
            st.monitor.replace(m);
        });
        let r = Self { button, state };
        r.set(None);
        r
    }

    pub fn set(&self, c: Option<&Combo>) {
        self.state.shown.replace(c.map_or_else(|| t("Record Shortcut").into(), pretty));
        if !self.state.recording.get() {
            self.button.setTitle(&ns(&self.state.shown.borrow()));
        }
    }

    pub fn view(&self) -> View {
        button_view(&self.button)
    }
}

impl From<Recorder> for View {
    fn from(r: Recorder) -> Self {
        r.view()
    }
}

/// The way macOS writes shortcuts, for example ⌃⌥⌘P.
pub fn pretty(c: &Combo) -> String {
    let mut out = String::new();
    for (m, s) in [(Mods::CTRL, '⌃'), (Mods::OPTION, '⌥'), (Mods::SHIFT, '⇧'), (Mods::CMD, '⌘')] {
        if c.mods().has(m) {
            out.push(s);
        }
    }
    for k in c.0.iter().filter(|k| k.modifier().is_none()) {
        out.push_str(&key_symbol(*k));
    }
    out
}

fn key_symbol(k: Key) -> String {
    match k.def().name {
        "return" => "↩".into(),
        "tab" => "⇥".into(),
        "space" => t("key|Space").into(),
        "backspace" => "⌫".into(),
        "delete" => "⌦".into(),
        "escape" => "⎋".into(),
        "arrow-left" => "←".into(),
        "arrow-right" => "→".into(),
        "arrow-up" => "↑".into(),
        "arrow-down" => "↓".into(),
        "page-up" => "⇞".into(),
        "page-down" => "⇟".into(),
        "home" => "↖".into(),
        "end" => "↘".into(),
        name => match k.def().kind {
            mou_core::keys::KeyKind::Char(c) => c.to_ascii_uppercase().to_string(),
            _ if name.starts_with('f') => name.to_uppercase(),
            _ => name.replace('-', " "),
        },
    }
}
