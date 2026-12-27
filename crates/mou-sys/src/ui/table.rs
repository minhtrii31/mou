//! A list with one selected row. Each row has a symbol, a title, and a line that explains it.

use super::controls::{font, symbol_image};
use super::menu::context_menu;
use super::{Ink, Item, Style, View, attach, mtm, ns, on_action};
use crate::guard::guard;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSBackgroundStyle, NSColor, NSControlTextEditingDelegate, NSEvent, NSImageView,
    NSLayoutConstraint, NSLayoutConstraintOrientation, NSLineBreakMode, NSScrollView, NSTableCellView,
    NSTableColumn, NSTableView, NSTableViewDataSource, NSTableViewDelegate, NSTableViewStyle, NSTextField,
    NSView,
};
use objc2_foundation::{
    NSIndexSet, NSInteger, NSMutableIndexSet, NSNotification, NSObject, NSObjectProtocol,
};
use std::cell::{Cell as Flag, RefCell};
use std::rc::Rc;

/// What the symbol of a row says, which decides its color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sign {
    /// What the row is about, in the accent color.
    #[default]
    Subject,
    /// The state of something, in gray.
    State,
    /// Something that needs attention, in orange.
    Warning,
}

/// What a row shows. Empty texts take no room.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub symbol: &'static str,
    pub sign: Sign,
    pub title: String,
    pub note: String,
    /// At the right edge.
    pub extra: String,
    /// The extra text is what matters in this row, so the title keeps its width and this is cut instead.
    pub wide_extra: bool,
    /// What the whole row says when the pointer rests on it, if the texts can be cut. Read by VoiceOver, too.
    pub full: String,
    /// A click opens something: an arrow at the right edge says so.
    pub opens: bool,
    /// Something that is switched off.
    pub dim: bool,
}

pub(super) struct CellIvars {
    tint: Retained<NSColor>,
}

define_class!(
    // SAFETY: NSTableCellView may be subclassed, and the class does not implement Drop.
    #[unsafe(super(NSTableCellView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouCell"]
    #[ivars = CellIvars]
    pub(super) struct Cell;

    impl Cell {
        // SAFETY: the signature is the one of NSTableCellView's method.
        #[unsafe(method(setBackgroundStyle:))]
        fn set_background_style(&self, s: NSBackgroundStyle) {
            // SAFETY: passes the call on with the same signature.
            let () = unsafe { msg_send![super(self), setBackgroundStyle: s] };
            guard((), || self.paint());
        }
    }
);

impl Cell {
    /// `tint` is the color of the symbol while the row is not selected.
    pub(super) fn new(tint: Ink) -> Retained<Self> {
        let c = Self::alloc(mtm()).set_ivars(CellIvars { tint: tint.color() });
        // SAFETY: NSTableCellView's `init` has this signature.
        unsafe { msg_send![super(c), init] }
    }

    /// Text changes its color on a selected row by itself, a symbol does not.
    pub(super) fn paint(&self) {
        // SAFETY: the image view is a subview of this cell.
        let Some(i) = (unsafe { self.imageView() }) else { return };
        if self.backgroundStyle() == NSBackgroundStyle::Emphasized {
            i.setContentTintColor(Some(&NSColor::alternateSelectedControlTextColor()));
        } else {
            i.setContentTintColor(Some(&self.ivars().tint));
        }
    }
}

/// Called with the number of a row.
type OnRow = Rc<dyn Fn(usize)>;

struct TableIvars {
    on_open: RefCell<Option<OnRow>>,
    on_delete: RefCell<Option<OnRow>>,
}

define_class!(
    // SAFETY: NSTableView may be subclassed, and the class does not implement Drop.
    #[unsafe(super(NSTableView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouTable"]
    #[ivars = TableIvars]
    struct Table;

    impl Table {
        /// Return does the same as a double click, and Delete the same as the button with the minus.
        // SAFETY: the signature is the one of NSResponder's method.
        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            const RETURN: [u16; 2] = [0x24, 0x4C];
            const DELETE: [u16; 2] = [0x33, 0x75];
            let i = self.ivars();
            let row = usize::try_from(self.selectedRow()).ok();
            let (open, delete) = (i.on_open.borrow().clone(), i.on_delete.borrow().clone());
            match (row, open, delete) {
                (Some(row), Some(f), _) if RETURN.contains(&e.keyCode()) => guard((), || f(row)),
                (Some(row), _, Some(f)) if DELETE.contains(&e.keyCode()) => guard((), || f(row)),
                // SAFETY: passes the event on with the same signature.
                _ => unsafe { msg_send![super(self), keyDown: e] },
            }
        }
    }
);

type OnSelect = Box<dyn Fn(Option<usize>)>;

struct Ivars {
    rows: RefCell<Vec<Row>>,
    on_select: OnSelect,
    /// Set while the program itself changes the selection.
    quiet: Flag<bool>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouTableSource"]
    #[ivars = Ivars]
    struct Source;

    // SAFETY: NSObjectProtocol has no rules to follow.
    unsafe impl NSObjectProtocol for Source {}

    // SAFETY: the method has the signature of the protocol.
    unsafe impl NSTableViewDataSource for Source {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn count(&self, _: &NSTableView) -> NSInteger {
            self.ivars().rows.borrow().len() as NSInteger
        }
    }

    // SAFETY: the protocol has only optional methods.
    unsafe impl NSControlTextEditingDelegate for Source {}

    // SAFETY: the methods have the signatures of the protocol.
    unsafe impl NSTableViewDelegate for Source {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn cell(
            &self,
            _: &NSTableView,
            _: Option<&NSTableColumn>,
            row: NSInteger,
        ) -> Option<Retained<NSView>> {
            guard(None, || self.ivars().rows.borrow().get(usize::try_from(row).ok()?).map(cell))
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selected(&self, n: &NSNotification) {
            guard((), || {
                if self.ivars().quiet.get() {
                    return;
                }
                let Some(t) = n.object().and_then(|o| o.downcast::<NSTableView>().ok()) else { return };
                (self.ivars().on_select)(usize::try_from(t.selectedRow()).ok());
            });
        }
    }
);

fn cell(r: &Row) -> Retained<NSView> {
    let cell = Cell::new(match r.sign {
        // Something that does not count here stays in the background, with its symbol.
        _ if r.dim => Ink::Secondary,
        Sign::Subject => Ink::Accent,
        Sign::State => Ink::Secondary,
        Sign::Warning => Ink::Warning,
    });
    let label = |text: &str, style: Style, color: &NSColor| {
        let l = NSTextField::labelWithString(&ns(text), mtm());
        l.setFont(Some(&font(style)));
        l.setTextColor(Some(color));
        l.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        l.setToolTip(Some(&ns(text)));
        l.setTranslatesAutoresizingMaskIntoConstraints(false);
        l.setContentCompressionResistancePriority_forOrientation(
            200.0,
            NSLayoutConstraintOrientation::Horizontal,
        );
        cell.addSubview(&l);
        l
    };
    let text = if r.dim { NSColor::secondaryLabelColor() } else { NSColor::labelColor() };
    let title = label(&r.title, Style::Body, &text);
    // SAFETY: the label is a subview of the cell, which keeps it alive.
    unsafe { cell.setTextField(Some(&title)) };
    let left = if r.symbol.is_empty() { 4.0 } else { 34.0 };
    let extra = label(&r.extra, Style::Note, &NSColor::secondaryLabelColor());
    let (stronger, weaker) = if r.wide_extra { (&title, &extra) } else { (&extra, &title) };
    for (l, priority) in [(stronger, 700.0), (weaker, 200.0)] {
        l.setContentCompressionResistancePriority_forOrientation(
            priority,
            NSLayoutConstraintOrientation::Horizontal,
        );
    }
    if !r.full.is_empty() {
        for l in [&title, &extra] {
            l.setToolTip(Some(&ns(&r.full)));
        }
        cell.setAccessibilityLabel(Some(&ns(&r.full)));
    }
    let mut end = -4.0;
    if r.opens {
        let i = NSImageView::new(mtm());
        i.setImage(symbol_image("chevron.right", 10.0).as_deref());
        i.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));
        i.setAccessibilityElement(false);
        i.setTranslatesAutoresizingMaskIntoConstraints(false);
        cell.addSubview(&i);
        i.trailingAnchor().constraintEqualToAnchor_constant(&cell.trailingAnchor(), -4.0).setActive(true);
        i.centerYAnchor().constraintEqualToAnchor(&cell.centerYAnchor()).setActive(true);
        end = -20.0;
    }
    let mut all = vec![
        title.leadingAnchor().constraintEqualToAnchor_constant(&cell.leadingAnchor(), left),
        title.trailingAnchor().constraintLessThanOrEqualToAnchor_constant(&extra.leadingAnchor(), -12.0),
        extra.trailingAnchor().constraintEqualToAnchor_constant(&cell.trailingAnchor(), end),
        extra.centerYAnchor().constraintEqualToAnchor(&cell.centerYAnchor()),
    ];
    if r.note.is_empty() {
        all.push(title.centerYAnchor().constraintEqualToAnchor(&cell.centerYAnchor()));
    } else {
        let note = label(&r.note, Style::Note, &NSColor::secondaryLabelColor());
        all.extend([
            title.bottomAnchor().constraintEqualToAnchor_constant(&cell.centerYAnchor(), 1.0),
            note.topAnchor().constraintEqualToAnchor_constant(&cell.centerYAnchor(), 1.0),
            note.leadingAnchor().constraintEqualToAnchor(&title.leadingAnchor()),
            note.trailingAnchor().constraintLessThanOrEqualToAnchor_constant(&extra.leadingAnchor(), -8.0),
        ]);
    }
    if !r.symbol.is_empty() {
        let i = NSImageView::new(mtm());
        i.setImage(symbol_image(r.symbol, 15.0).as_deref());
        i.setAccessibilityElement(false);
        i.setTranslatesAutoresizingMaskIntoConstraints(false);
        cell.addSubview(&i);
        // SAFETY: the image is a subview of the cell, which keeps it alive.
        unsafe { cell.setImageView(Some(&i)) };
        all.extend([
            i.centerXAnchor().constraintEqualToAnchor_constant(&cell.leadingAnchor(), 16.0),
            i.centerYAnchor().constraintEqualToAnchor(&cell.centerYAnchor()),
        ]);
    }
    all.iter().for_each(|c| c.setActive(true));
    cell.paint();
    Retained::into_super(Retained::into_super(cell))
}

#[derive(Clone)]
pub struct List {
    scroll: Retained<NSScrollView>,
    table: Retained<Table>,
    source: Retained<Source>,
    height: Retained<NSLayoutConstraint>,
    most: usize,
    steady: bool,
}

impl List {
    /// With `tall` rows there is room for a note below the title. More than `most` rows scroll.
    pub fn new(name: &str, tall: bool, most: usize, on_select: impl Fn(Option<usize>) + 'static) -> Self {
        let table = Table::alloc(mtm())
            .set_ivars(TableIvars { on_open: RefCell::new(None), on_delete: RefCell::new(None) });
        // SAFETY: NSTableView's `init` has this signature.
        let table: Retained<Table> = unsafe { msg_send![super(table), init] };
        table.setAccessibilityLabel(Some(&ns(name)));
        table.setStyle(NSTableViewStyle::Inset);
        table.setRowHeight(if tall { 46.0 } else { 34.0 });
        table.setBackgroundColor(&NSColor::clearColor());
        table.setAllowsEmptySelection(true);
        table.setHeaderView(None);
        table.addTableColumn(&NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm()), &ns("row")));
        let source = Source::alloc(mtm()).set_ivars(Ivars {
            rows: RefCell::default(),
            on_select: Box::new(on_select),
            quiet: Flag::new(false),
        });
        // SAFETY: NSObject's `init` has this signature.
        let source: Retained<Source> = unsafe { msg_send![super(source), init] };
        // SAFETY: the object implements both protocols, and `attach` keeps it alive.
        unsafe {
            table.setDataSource(Some(ProtocolObject::from_ref(&*source)));
            table.setDelegate(Some(ProtocolObject::from_ref(&*source)));
        }
        attach(&table, &source);
        let scroll = NSScrollView::new(mtm());
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDrawsBackground(false);
        scroll.setDocumentView(Some(&table));
        let height = scroll.heightAnchor().constraintEqualToConstant(60.0);
        height.setActive(true);
        let me = Self { scroll, table, source, height, most, steady: false };
        me.fit(0);
        me
    }

    fn fit(&self, rows: usize) {
        let each = self.table.rowHeight() + self.table.intercellSpacing().height;
        self.height.setConstant(rows.clamp(1, self.most) as f64 * each + 20.0);
    }

    /// Calls the closure for a click on a row, and for Return.
    pub fn on_click(&self, f: impl Fn(usize) + 'static) {
        self.on_open(f);
        // SAFETY: the target of `on_open` implements the selector.
        unsafe {
            self.table.setDoubleAction(None);
            self.table.setAction(Some(sel!(fire:)));
        }
    }

    /// The menu for a right click on a row.
    pub fn on_menu(&self, build: impl Fn(usize) -> Vec<Item> + 'static) {
        let me = objc2::rc::Weak::from_retained(&self.table);
        let build = move || {
            let row = me.load().and_then(|t| usize::try_from(t.clickedRow()).ok());
            row.map(&build).unwrap_or_default()
        };
        let menu = context_menu(build);
        // SAFETY: called on the main thread, and the table keeps the menu alive.
        unsafe { self.table.setMenu(Some(&menu)) };
    }

    /// Always as high as this many rows, for a list that grows while one looks at it.
    #[must_use]
    pub fn steady(self) -> Self {
        self.fit(self.most);
        Self { steady: true, ..self }
    }

    /// Calls the closure for a double click on a row, and for Return.
    pub fn on_open(&self, f: impl Fn(usize) + 'static) {
        let f: Rc<dyn Fn(usize)> = Rc::new(f);
        self.table.ivars().on_open.replace(Some(f.clone()));
        let me = objc2::rc::Weak::from_retained(&self.table);
        on_action(&self.table, move || {
            if let Some(i) = me.load().and_then(|t| usize::try_from(t.clickedRow()).ok()) {
                f(i);
            }
        });
        // Only double clicks should count, so the action of a single click is removed again.
        // SAFETY: the target set above implements the selector.
        unsafe {
            self.table.setAction(None);
            self.table.setDoubleAction(Some(sel!(fire:)));
        }
    }

    /// Calls the closure with the selected row when the user presses Delete.
    pub fn on_delete(&self, f: impl Fn(usize) + 'static) {
        self.table.ivars().on_delete.replace(Some(Rc::new(f)));
    }

    /// Replaces the rows and keeps the selection if the row still exists.
    pub fn set(&self, rows: Vec<Row>, selected: Option<usize>) {
        let i = self.source.ivars();
        let same = *i.rows.borrow() == rows;
        let count = rows.len();
        i.quiet.set(true);
        if !same {
            let old = i.rows.replace(rows);
            if old.len() == count {
                // Making a row is slow compared to everything else here, so the others stay.
                let changed = NSMutableIndexSet::new();
                for (n, _) in old.iter().zip(&*i.rows.borrow()).enumerate().filter(|(_, (a, b))| a != b) {
                    changed.addIndex(n);
                }
                self.table.reloadDataForRowIndexes_columnIndexes(&changed, &NSIndexSet::indexSetWithIndex(0));
            } else {
                self.table.reloadData();
            }
            if !self.steady {
                self.fit(count);
            }
        }
        match selected.filter(|s| *s < count) {
            Some(s) => {
                self.table.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(s), false);
                self.table.scrollRowToVisible(s as NSInteger);
            }
            // SAFETY: a sender is optional.
            None => unsafe { self.table.deselectAll(None::<&AnyObject>) },
        }
        i.quiet.set(false);
    }

    pub fn selected(&self) -> Option<usize> {
        usize::try_from(self.table.selectedRow()).ok()
    }

    pub fn view(&self) -> View {
        View(Retained::into_super(self.scroll.clone()))
    }
}
