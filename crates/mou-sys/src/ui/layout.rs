//! Rows, columns, and cards.

use super::{Ink, Label, Style, Symbol, View, mark, mtm};
use objc2::rc::Retained;
use objc2_app_kit::{
    NSBox, NSBoxType, NSColor, NSLayoutAttribute, NSLayoutConstraint, NSLayoutConstraintOrientation,
    NSScrollView, NSStackView, NSStackViewDistribution, NSTextField, NSTitlePosition,
    NSUserInterfaceLayoutOrientation, NSView,
};
use objc2_foundation::{NSArray, NSEdgeInsets, NSSize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
}

fn stack(views: Vec<View>, vertical: bool, gap: f64) -> Retained<NSStackView> {
    let views: Vec<Retained<NSView>> = views.into_iter().map(|v| v.0).collect();
    let s = NSStackView::stackViewWithViews(&NSArray::from_retained_slice(&views), mtm());
    s.setOrientation(if vertical {
        NSUserInterfaceLayoutOrientation::Vertical
    } else {
        NSUserInterfaceLayoutOrientation::Horizontal
    });
    s.setSpacing(gap);
    s.setDistribution(NSStackViewDistribution::Fill);
    s
}

/// Views below each other, aligned to the left.
pub fn column(gap: f64, views: Vec<View>) -> View {
    let s = stack(views, true, gap);
    s.setAlignment(NSLayoutAttribute::Leading);
    s.setHuggingPriority_forOrientation(750.0, NSLayoutConstraintOrientation::Vertical);
    View(Retained::into_super(s))
}

/// Views below each other that all take the full width.
pub fn sections(gap: f64, views: Vec<View>) -> View {
    let all: Vec<_> = views.iter().map(|v| v.0.clone()).collect();
    let c = column(gap, views);
    for v in all {
        v.widthAnchor().constraintEqualToAnchor(&c.0.widthAnchor()).setActive(true);
    }
    c
}

/// Views next to each other.
pub fn row(gap: f64, align: Align, views: Vec<View>) -> View {
    let s = stack(views, false, gap);
    s.setAlignment(match align {
        Align::Start => NSLayoutAttribute::Top,
        Align::Center => NSLayoutAttribute::CenterY,
    });
    View(Retained::into_super(s))
}

/// Views next to each other that all have the same width and share the whole width.
pub fn equal_row(gap: f64, views: Vec<View>) -> View {
    let s = stack(views, false, gap);
    s.setDistribution(NSStackViewDistribution::FillEqually);
    s.setAlignment(NSLayoutAttribute::Top);
    View(Retained::into_super(s))
}

/// A place whose content changes.
#[derive(Clone)]
pub struct Holder(Retained<NSView>);

impl Default for Holder {
    fn default() -> Self {
        Self(NSView::new(mtm()))
    }
}

impl Holder {
    pub fn set(&self, v: &View) {
        if self.0.subviews().iter().any(|old| old == v.0) {
            return;
        }
        for old in &self.0.subviews() {
            old.removeFromSuperview();
        }
        pin(&self.0, &v.0, NSEdgeInsets { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0 }, true);
    }

    pub fn view(&self) -> View {
        View(self.0.clone())
    }
}

/// Takes all space that is left.
pub fn spacer() -> View {
    let v = NSView::new(mtm());
    for o in [NSLayoutConstraintOrientation::Horizontal, NSLayoutConstraintOrientation::Vertical] {
        v.setContentHuggingPriority_forOrientation(1.0, o);
    }
    View(v)
}

/// A rounded area with rows, as in System Settings. Lines separate the rows.
pub fn card(rows: Vec<View>) -> View {
    let b = NSBox::new(mtm());
    b.setBoxType(NSBoxType::Custom);
    b.setTitlePosition(NSTitlePosition::NoTitle);
    b.setContentViewMargins(NSSize::new(0.0, 0.0));
    // The ground alone is too faint for someone who asked for more contrast.
    b.setBorderWidth(if super::strong_contrast() { 1.0 } else { 0.0 });
    b.setBorderColor(&NSColor::separatorColor());
    b.setCornerRadius(RADIUS);
    b.setFillColor(&NSColor::quaternarySystemFillColor());
    let inner = NSView::new(mtm());
    let content = group(rows);
    pin(&inner, &content.0, NSEdgeInsets { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0 }, true);
    b.setContentView(Some(&inner));
    View(Retained::into_super(b))
}

/// Rows of a card that are shown and hidden together. Lines separate them.
pub fn group(rows: Vec<View>) -> View {
    let mut lines = Vec::new();
    for (i, r) in rows.into_iter().enumerate() {
        if i > 0 {
            // The line belongs to the row below it, so that both can be hidden together.
            let line = NSBox::new(mtm());
            line.setBoxType(NSBoxType::Separator);
            line.setTranslatesAutoresizingMaskIntoConstraints(false);
            r.0.addSubview(&line);
            for c in [
                line.topAnchor().constraintEqualToAnchor(&r.0.topAnchor()),
                line.leadingAnchor().constraintEqualToAnchor_constant(&r.0.leadingAnchor(), INSET),
                line.trailingAnchor().constraintEqualToAnchor_constant(&r.0.trailingAnchor(), -INSET),
            ] {
                c.setActive(true);
            }
        }
        lines.push(r);
    }
    sections(0.0, lines)
}

pub(super) const NONE: NSEdgeInsets = NSEdgeInsets { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0 };

/// Corners and side margins of cards. A control in a corner keeps the same center.
const RADIUS: f64 = 14.0;
const INSET: f64 = 14.0;

/// A row of a card: name and explanation on the left, a control on the right.
pub fn line(title: &str, note: &str, control: Option<View>) -> View {
    row_of(title, note, None, control)
}

/// The same with an explanation that changes. Hide it while there is nothing to say.
pub fn live_line(title: &str, note: Option<&Label>, control: Option<View>) -> View {
    row_of(title, "", note, control)
}

/// The same with an explanation, and below it where the value comes from.
pub fn line_from(title: &str, note: &str, from: &Label, control: View) -> View {
    row_of(title, note, Some(from), Some(control))
}

fn row_of(title: &str, note: &str, live: Option<&Label>, control: Option<View>) -> View {
    let v = NSView::new(mtm());
    let mut texts = Vec::new();
    if !title.is_empty() {
        texts.push(View::from(Label::new(title, Style::Body)));
    }
    if !note.is_empty() {
        texts.push(View::from(Label::new(note, Style::Note)));
    }
    texts.extend(live.map(View::from));
    let left = sections(2.0, texts).0;
    left.setTranslatesAutoresizingMaskIntoConstraints(false);
    v.addSubview(&left);
    let mut all = vec![
        left.leadingAnchor().constraintEqualToAnchor_constant(&v.leadingAnchor(), INSET),
        left.centerYAnchor().constraintEqualToAnchor(&v.centerYAnchor()),
        left.topAnchor().constraintGreaterThanOrEqualToAnchor_constant(&v.topAnchor(), 9.0),
        v.heightAnchor().constraintGreaterThanOrEqualToConstant(42.0),
    ];
    match control {
        Some(c) => {
            let c = c.0;
            if c.downcast_ref::<NSTextField>().is_some() {
                // A value takes just the room it needs, so that it ends where the controls of the other rows do.
                c.setContentHuggingPriority_forOrientation(600.0, NSLayoutConstraintOrientation::Horizontal);
                c.setContentCompressionResistancePriority_forOrientation(
                    600.0,
                    NSLayoutConstraintOrientation::Horizontal,
                );
            }
            c.setTranslatesAutoresizingMaskIntoConstraints(false);
            v.addSubview(&c);
            all.extend([
                c.trailingAnchor().constraintEqualToAnchor_constant(&v.trailingAnchor(), -INSET),
                c.centerYAnchor().constraintEqualToAnchor(&v.centerYAnchor()),
                c.topAnchor().constraintGreaterThanOrEqualToAnchor_constant(&v.topAnchor(), 7.0),
                c.leadingAnchor().constraintEqualToAnchor_constant(&left.trailingAnchor(), 16.0),
            ]);
        }
        None => all.push(left.trailingAnchor().constraintEqualToAnchor_constant(&v.trailingAnchor(), -INSET)),
    }
    all.iter().for_each(|c| c.setActive(true));
    View(v)
}

/// A row of a card with any content in its full width.
pub fn wide(content: View) -> View {
    let v = NSView::new(mtm());
    pin(&v, &content.0, NSEdgeInsets { top: 11.0, left: INSET, bottom: 11.0, right: INSET }, true);
    View(v)
}

/// Something that needs attention: an orange sign, and the text in its normal color, because orange is hard to read.
pub fn warning(text: &Label) -> View {
    let sign = Symbol::new("exclamationmark.triangle", 15.0);
    sign.tint(Ink::Warning);
    row(8.0, Align::Center, vec![sign.view(), text.view()])
}

/// What a page says when it has nothing to show: a symbol, a headline, a short text, and what to do next.
pub fn empty(symbol: &str, title: &str, text: &str, buttons: Vec<View>) -> View {
    let mut parts = vec![
        mark(symbol, 36.0),
        Label::new(title, Style::Title).centered().wrap(READABLE).view(),
        Label::new(text, Style::Body).subdued().centered().wrap(READABLE).view(),
    ];
    if !buttons.is_empty() {
        parts.push(row(8.0, Align::Center, buttons));
    }
    let texts: Vec<_> = parts[1..3].iter().map(|v| v.0.clone()).collect();
    let c = stack(parts, true, 10.0);
    c.setAlignment(NSLayoutAttribute::CenterX);
    if let Some(sign) = c.arrangedSubviews().iter().next() {
        c.setCustomSpacing_afterView(16.0, &sign);
    }
    // Texts that wrap have no width of their own.
    for t in texts {
        t.widthAnchor().constraintEqualToAnchor(&c.widthAnchor()).setActive(true);
    }
    let wish = c.widthAnchor().constraintEqualToConstant(READABLE);
    wish.setPriority(600.0);
    wish.setActive(true);
    let v = NSView::new(mtm());
    c.setTranslatesAutoresizingMaskIntoConstraints(false);
    v.addSubview(&c);
    for k in [
        c.centerXAnchor().constraintEqualToAnchor(&v.centerXAnchor()),
        c.leadingAnchor().constraintGreaterThanOrEqualToAnchor_constant(&v.leadingAnchor(), INSET),
        c.topAnchor().constraintEqualToAnchor_constant(&v.topAnchor(), 24.0),
        v.bottomAnchor().constraintEqualToAnchor_constant(&c.bottomAnchor(), 24.0),
    ] {
        k.setActive(true);
    }
    View(v)
}

/// Longer lines of centered text are hard to follow.
const READABLE: f64 = 420.0;

/// Views below each other, each in the middle.
pub fn centered(gap: f64, views: Vec<View>) -> View {
    let s = stack(views, true, gap);
    s.setAlignment(NSLayoutAttribute::CenterX);
    View(Retained::into_super(s))
}

/// A title, a card, and a note below it. Empty texts are left out.
pub fn section(title: &str, note: &str, content: View) -> View {
    section_with(title, note, vec![], content)
}

/// The same with controls for the whole card at the right of the title.
pub fn section_with(title: &str, note: &str, tools: Vec<View>, content: View) -> View {
    let mut parts = Vec::new();
    let indent = |v: View, top: f64| {
        let holder = NSView::new(mtm());
        pin(&holder, &v.0, NSEdgeInsets { top, left: INSET, bottom: 0.0, right: INSET }, true);
        View(holder)
    };
    if !title.is_empty() {
        let mut head = vec![Label::new(title, Style::Heading).single_line().into()];
        if !tools.is_empty() {
            head.push(spacer());
            head.extend(tools);
        }
        parts.push(indent(row(6.0, Align::Center, head), 0.0));
    }
    parts.push(content);
    if !note.is_empty() {
        parts.push(indent(Label::new(note, Style::Note).into(), 0.0));
    }
    sections(8.0, parts)
}

/// Fixes a view to the edges of another one. Without `fill`, it may be narrower.
pub(super) fn pin(outer: &NSView, inner: &NSView, e: NSEdgeInsets, fill: bool) {
    let [top, left, bottom, right] = edges(outer, inner, e, fill);
    [top, left, bottom, right].iter().for_each(|c| c.setActive(true));
}

/// The same, but the rules for the top, left, bottom, and right are not active yet.
pub(super) fn edges(
    outer: &NSView,
    inner: &NSView,
    e: NSEdgeInsets,
    fill: bool,
) -> [Retained<NSLayoutConstraint>; 4] {
    inner.setTranslatesAutoresizingMaskIntoConstraints(false);
    outer.addSubview(inner);
    let right = outer.trailingAnchor();
    let right = if fill {
        right.constraintEqualToAnchor_constant(&inner.trailingAnchor(), e.right)
    } else {
        right.constraintGreaterThanOrEqualToAnchor_constant(&inner.trailingAnchor(), e.right)
    };
    [
        inner.topAnchor().constraintEqualToAnchor_constant(&outer.topAnchor(), e.top),
        inner.leadingAnchor().constraintEqualToAnchor_constant(&outer.leadingAnchor(), e.left),
        outer.bottomAnchor().constraintEqualToAnchor_constant(&inner.bottomAnchor(), e.bottom),
        right,
    ]
}

/// Wider content is hard to read.
const WIDEST: f64 = 600.0;

/// Makes tall content scroll. The content stays in the middle of a wide window.
pub fn scroller(content: View) -> View {
    let s = NSScrollView::new(mtm());
    s.setHasVerticalScroller(true);
    s.setDrawsBackground(false);
    s.setAutohidesScrollers(true);
    let doc = super::window::flipped();
    doc.setTranslatesAutoresizingMaskIntoConstraints(false);
    let c = content.0;
    c.setTranslatesAutoresizingMaskIntoConstraints(false);
    doc.addSubview(&c);
    s.setDocumentView(Some(&doc));
    let clip = s.contentView();
    let fill = c.leadingAnchor().constraintEqualToAnchor_constant(&doc.leadingAnchor(), 24.0);
    fill.setPriority(700.0);
    for c in [
        doc.topAnchor().constraintEqualToAnchor(&clip.topAnchor()),
        doc.leadingAnchor().constraintEqualToAnchor(&clip.leadingAnchor()),
        doc.trailingAnchor().constraintEqualToAnchor(&clip.trailingAnchor()),
        c.topAnchor().constraintEqualToAnchor_constant(&doc.topAnchor(), 16.0),
        doc.bottomAnchor().constraintEqualToAnchor_constant(&c.bottomAnchor(), 28.0),
        c.centerXAnchor().constraintEqualToAnchor(&doc.centerXAnchor()),
        c.widthAnchor().constraintLessThanOrEqualToConstant(WIDEST),
        c.leadingAnchor().constraintGreaterThanOrEqualToAnchor_constant(&doc.leadingAnchor(), 24.0),
        fill,
    ] {
        c.setActive(true);
    }
    View(Retained::into_super(s))
}

/// A fixed distance around a view.
pub fn padded(v: View, x: f64, y: f64) -> View {
    let holder = NSView::new(mtm());
    pin(&holder, &v.0, NSEdgeInsets { top: y, left: x, bottom: y, right: x }, true);
    View(holder)
}
