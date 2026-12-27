//! Labels, buttons, sliders, and other single controls.

use super::{View, attach, mtm, ns, on_action};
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
    NSControlTextEditingDelegate, NSEvent, NSEventMask, NSEventModifierFlags, NSFont, NSFontWeightSemibold,
    NSImage, NSImageSymbolConfiguration, NSImageView, NSLayoutConstraintOrientation, NSLineBreakMode,
    NSPopUpButton, NSScrollView, NSSegmentDistribution, NSSegmentedControl, NSSlider, NSSwitch, NSTextField,
    NSTextFieldDelegate, NSTextView,
};
use objc2_app_kit::{NSFontAttributeName, NSForegroundColorAttributeName};
use objc2_foundation::{
    NSAttributedString, NSDictionary, NSNotification, NSObject, NSObjectProtocol, NSSize,
};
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
    /// The largest text of a window.
    Large,
    Title,
    Heading,
    Body,
    /// Smaller and less prominent.
    Note,
    Warning,
    /// Every character has the same width.
    Code,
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
            if self.maximumNumberOfLines() != 1 && (self.preferredMaxLayoutWidth() - size.width).abs() > 0.5 {
                self.setPreferredMaxLayoutWidth(size.width);
            }
        }
    }
);

#[derive(Clone)]
pub struct Label(Retained<NSTextField>);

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
        let small = NSFont::smallSystemFontSize();
        let normal = NSFont::systemFontSize();
        // SAFETY: reads a constant of the framework.
        let bold = unsafe { NSFontWeightSemibold };
        let font = match style {
            Style::Large => NSFont::systemFontOfSize_weight(28.0, bold),
            Style::Title => NSFont::systemFontOfSize_weight(20.0, bold),
            Style::Heading => NSFont::systemFontOfSize_weight(normal, bold),
            Style::Body => NSFont::systemFontOfSize(normal),
            Style::Note | Style::Warning => NSFont::systemFontOfSize(small),
            Style::Code => NSFont::monospacedSystemFontOfSize_weight(small, 0.0),
        };
        l.setFont(Some(&font));
        match style {
            Style::Note => l.setTextColor(Some(&NSColor::secondaryLabelColor())),
            Style::Warning => l.setTextColor(Some(&NSColor::systemOrangeColor())),
            _ => {}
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

/// A symbol that can change, with the movement the system has for that.
#[derive(Clone)]
pub struct Symbol(Retained<NSImageView>, Rc<RefCell<String>>, f64);

impl Symbol {
    pub fn new(name: &str, size: f64) -> Self {
        let v = NSImageView::new(mtm());
        v.setAccessibilityElement(false);
        let s = Self(v, Rc::default(), size);
        s.set(name);
        s
    }

    pub fn set(&self, name: &str) {
        if *self.1.borrow() == name {
            return;
        }
        let first = self.1.replace(name.into()).is_empty();
        let c = NSImageSymbolConfiguration::configurationWithPointSize_weight(self.2, 0.0);
        let i = NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(name), None)
            .and_then(|i| i.imageWithSymbolConfiguration(&c));
        let Some(i) = i else { return };
        if !first && super::animation_allowed() && self.0.window().is_some_and(|w| w.isVisible()) {
            crate::symbols::replace(&self.0, &i);
        } else {
            self.0.setImage(Some(&i));
        }
    }

    pub fn tint(&self, ink: Option<super::Ink>) {
        self.0.setContentTintColor(ink.map(super::Ink::color).as_deref());
    }

    pub fn view(&self) -> View {
        View(Retained::into_super(Retained::into_super(self.0.clone())))
    }
}

/// The icon of this app.
pub fn app_icon(size: f64) -> View {
    let v = NSImageView::new(mtm());
    // SAFETY: reads a constant of the framework.
    v.setImage(NSImage::imageNamed(unsafe { objc2_app_kit::NSImageNameApplicationIcon }).as_deref());
    v.setAccessibilityElement(false);
    let v = View(Retained::into_super(Retained::into_super(v)));
    v.width(size).height(size)
}

/// A picture from the system's symbol set.
pub fn image(symbol: &str, size: f64) -> View {
    let v = NSImageView::new(mtm());
    if let Some(i) = NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(symbol), None) {
        let c = NSImageSymbolConfiguration::configurationWithPointSize_weight(size, 0.0);
        v.setImage(i.imageWithSymbolConfiguration(&c).as_deref());
    }
    v.setAccessibilityElement(false);
    View(Retained::into_super(Retained::into_super(v)))
}

#[derive(Clone)]
pub struct Button(Retained<NSButton>);

impl Button {
    pub fn new(title: &str, on_click: impl Fn() + 'static) -> Self {
        let b = NSButton::new(mtm());
        b.setTitle(&ns(title));
        b.setBezelStyle(NSBezelStyle::Push);
        on_action(&b, on_click);
        Self(b)
    }

    /// Only a symbol. `name` is what VoiceOver says and what the tool tip shows.
    pub fn symbol(symbol: &str, name: &str, on_click: impl Fn() + 'static) -> Self {
        let b = NSButton::new(mtm());
        b.setTitle(&ns(""));
        b.setBezelStyle(NSBezelStyle::Push);
        b.setImage(
            NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(symbol), Some(&ns(name)))
                .as_deref(),
        );
        b.setImagePosition(NSCellImagePosition::ImageOnly);
        b.setAccessibilityLabel(Some(&ns(name)));
        b.setToolTip(Some(&ns(name)));
        on_action(&b, on_click);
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

    /// Without a frame, for places with many buttons.
    #[must_use]
    pub fn plain(self) -> Self {
        self.0.setBordered(false);
        self
    }

    /// Glass, for a button that floats on a picture.
    #[must_use]
    pub fn glass(self) -> Self {
        self.0.setBezelStyle(NSBezelStyle::Glass);
        self.0.setBorderShape(NSControlBorderShape::Capsule);
        self.0.setControlSize(NSControlSize::Large);
        // The pictures are dark enough for white text in both looks, so the glass is always the dark one.
        // SAFETY: reads a constant of the framework.
        let dark = unsafe { objc2_app_kit::NSAppearanceNameDarkAqua };
        let look = objc2_app_kit::NSAppearance::appearanceNamed(dark);
        objc2_app_kit::NSAppearanceCustomization::setAppearance(&*self.0, look.as_deref());
        self.whiten();
        self
    }

    /// A large button for the one thing to do next.
    #[must_use]
    pub fn large(self) -> Self {
        self.0.setControlSize(NSControlSize::Large);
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

    /// Less prominent than the text next to it.
    #[must_use]
    pub fn quiet(self) -> Self {
        self.0.setBordered(false);
        self.0.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));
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
        if self.0.bezelStyle() == NSBezelStyle::Glass {
            self.whiten();
        }
    }

    /// The system color of a title on glass takes on the color below it, and gets too faint for a picture
    /// when another window is in front.
    fn whiten(&self) {
        let white = NSColor::whiteColor();
        self.0.setContentTintColor(Some(&white));
        let font = self.0.font().unwrap_or_else(|| NSFont::systemFontOfSize(NSFont::systemFontSize()));
        // SAFETY: reads constants of the framework.
        let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
        let values: [&AnyObject; 2] = [&font, &white];
        let looks = NSDictionary::from_slices(&keys, &values);
        // SAFETY: each key has a value of its type.
        let title = unsafe {
            NSAttributedString::initWithString_attributes(
                NSAttributedString::alloc(),
                &self.0.title(),
                Some(&looks),
            )
        };
        self.0.setAttributedTitle(&title);
        if let Some(i) = self.0.image() {
            let colors = objc2_foundation::NSArray::from_retained_slice(&[white]);
            let c = objc2_app_kit::NSImageSymbolConfiguration::configurationWithPaletteColors(&colors);
            self.0.setImage(i.imageWithSymbolConfiguration(&c).as_deref());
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
    pub fn new(title: &str, on_change: impl Fn(bool) + 'static) -> Self {
        let b = NSButton::new(mtm());
        b.setButtonType(NSButtonType::Switch);
        b.setTitle(&ns(title));
        let me = objc2::rc::Weak::from_retained(&b);
        on_action(&b, move || {
            if let Some(b) = me.load() {
                on_change(b.state() == NSControlStateValueOn);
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
pub fn disclosure(name: &str, open: bool, on_change: impl Fn(bool) + 'static) -> View {
    let b = NSButton::new(mtm());
    b.setBezelStyle(NSBezelStyle::PushDisclosure);
    b.setButtonType(NSButtonType::PushOnPushOff);
    b.setState(if open { NSControlStateValueOn } else { NSControlStateValueOff });
    b.setTitle(&ns(""));
    b.setAccessibilityLabel(Some(&ns(name)));
    let me = objc2::rc::Weak::from_retained(&b);
    on_action(&b, move || {
        if let Some(b) = me.load() {
            on_change(b.state() == NSControlStateValueOn);
        }
    });
    button_view(&b)
}

/// A picture that can be chosen, with its name below it.
#[derive(Clone)]
pub struct Tile {
    view: View,
    button: Retained<NSButton>,
}

impl Tile {
    pub fn new(name: &str, picture: &super::Canvas, on_choose: impl Fn() + 'static) -> Self {
        let b = NSButton::new(mtm());
        b.setButtonType(NSButtonType::Radio);
        b.setTitle(&ns(""));
        b.setTransparent(true);
        b.setAccessibilityLabel(Some(&ns(name)));
        on_action(&b, on_choose);
        let label = Label::new(name, Style::Note).single_line().centered();
        let all = super::sections(5.0, vec![picture.view(), label.view()]);
        // The button covers the picture and the name, so both can be clicked.
        super::layout::pin(
            &all.0,
            &b,
            objc2_foundation::NSEdgeInsets { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0 },
            true,
        );
        Self { view: all, button: b }
    }

    pub fn set(&self, on: bool) {
        self.button.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
    }

    pub fn view(&self) -> View {
        self.view.clone()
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
                on_change(s.state() == NSControlStateValueOn);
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
                on_change(s.doubleValue());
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
            if let Some(i) = me.load().and_then(|s| usize::try_from(s.selectedSegment()).ok()) {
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
        p.setAccessibilityLabel(Some(&ns(name)));
        let me = objc2::rc::Weak::from_retained(&p);
        on_action(&p, move || {
            if let Some(i) = me.load().and_then(|p| usize::try_from(p.indexOfSelectedItem()).ok()) {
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

    pub fn select(&self, i: usize) {
        self.0.selectItemAtIndex(i as isize);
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
        text.setFont(Some(&NSFont::monospacedSystemFontOfSize_weight(NSFont::smallSystemFontSize(), 0.0)));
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

    /// Replaces the text. With `to_end`, the last line becomes visible.
    pub fn set(&self, t: &str, to_end: bool) {
        self.text.setString(&ns(t));
        if to_end {
            let end = t.encode_utf16().count();
            self.text.scrollRangeToVisible(objc2_foundation::NSRange::new(end, 0));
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
        button.setAccessibilityLabel(Some(&ns(name)));
        button.widthAnchor().constraintGreaterThanOrEqualToConstant(150.0).setActive(true);
        let on_record = Rc::new(on_record);
        let (weak, st) = (objc2::rc::Weak::from_retained(&button), state.clone());
        on_action(&button, move || {
            let Some(b) = weak.load() else { return };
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
