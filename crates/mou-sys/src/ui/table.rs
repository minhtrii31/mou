//! A list with one selected row. Each row has a symbol, a title, and a line that explains it.

use super::{View, attach, mtm, ns, on_action};
use crate::guard::guard;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSColor, NSControlTextEditingDelegate, NSFont, NSImage, NSImageSymbolConfiguration,
    NSImageView, NSLayoutConstraint, NSLayoutConstraintOrientation, NSLineBreakMode, NSScrollView,
    NSTableCellView, NSTableColumn, NSTableView, NSTableViewDataSource, NSTableViewDelegate,
    NSTableViewStyle, NSTextField, NSView,
};
use objc2_foundation::{NSIndexSet, NSInteger, NSNotification, NSObject, NSObjectProtocol};
use std::cell::{Cell, RefCell};

/// What a row shows. Empty texts take no room.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub symbol: &'static str,
    pub title: String,
    pub note: String,
    /// At the right edge.
    pub extra: String,
    /// Something that is switched off.
    pub dim: bool,
}

type OnSelect = Box<dyn Fn(Option<usize>)>;

struct Ivars {
    rows: RefCell<Vec<Row>>,
    on_select: OnSelect,
    /// Set while the program itself changes the selection.
    quiet: Cell<bool>,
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
    let cell = NSTableCellView::new(mtm());
    let label = |text: &str, size: f64, color: &NSColor| {
        let l = NSTextField::labelWithString(&ns(text), mtm());
        l.setFont(Some(&NSFont::systemFontOfSize(size)));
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
    let title = label(&r.title, NSFont::systemFontSize(), &text);
    // SAFETY: the label is a subview of the cell, which keeps it alive.
    unsafe { cell.setTextField(Some(&title)) };
    let left = if r.symbol.is_empty() { 4.0 } else { 34.0 };
    let extra = label(&r.extra, NSFont::smallSystemFontSize(), &NSColor::secondaryLabelColor());
    extra.setContentCompressionResistancePriority_forOrientation(
        800.0,
        NSLayoutConstraintOrientation::Horizontal,
    );
    let mut all = vec![
        title.leadingAnchor().constraintEqualToAnchor_constant(&cell.leadingAnchor(), left),
        title.trailingAnchor().constraintLessThanOrEqualToAnchor_constant(&extra.leadingAnchor(), -8.0),
        extra.trailingAnchor().constraintEqualToAnchor_constant(&cell.trailingAnchor(), -4.0),
        extra.centerYAnchor().constraintEqualToAnchor(&cell.centerYAnchor()),
    ];
    if r.note.is_empty() {
        all.push(title.centerYAnchor().constraintEqualToAnchor(&cell.centerYAnchor()));
    } else {
        let note = label(&r.note, NSFont::smallSystemFontSize(), &NSColor::secondaryLabelColor());
        all.extend([
            title.bottomAnchor().constraintEqualToAnchor_constant(&cell.centerYAnchor(), 1.0),
            note.topAnchor().constraintEqualToAnchor_constant(&cell.centerYAnchor(), 1.0),
            note.leadingAnchor().constraintEqualToAnchor(&title.leadingAnchor()),
            note.trailingAnchor().constraintLessThanOrEqualToAnchor_constant(&extra.leadingAnchor(), -8.0),
        ]);
    }
    if !r.symbol.is_empty() {
        let i = NSImageView::new(mtm());
        let c = NSImageSymbolConfiguration::configurationWithPointSize_weight(16.0, 0.0);
        i.setImage(
            NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(r.symbol), None)
                .and_then(|i| i.imageWithSymbolConfiguration(&c))
                .as_deref(),
        );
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
    Retained::into_super(cell)
}

#[derive(Clone)]
pub struct List {
    scroll: Retained<NSScrollView>,
    table: Retained<NSTableView>,
    source: Retained<Source>,
    height: Retained<NSLayoutConstraint>,
    most: usize,
}

impl List {
    /// With `tall` rows there is room for a note below the title. More than `most` rows scroll.
    pub fn new(name: &str, tall: bool, most: usize, on_select: impl Fn(Option<usize>) + 'static) -> Self {
        let table = NSTableView::new(mtm());
        table.setAccessibilityLabel(Some(&ns(name)));
        table.setStyle(NSTableViewStyle::Inset);
        table.setRowHeight(if tall { 44.0 } else { 28.0 });
        table.setBackgroundColor(&NSColor::clearColor());
        table.setAllowsEmptySelection(true);
        table.setHeaderView(None);
        table.addTableColumn(&NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm()), &ns("row")));
        let source = Source::alloc(mtm()).set_ivars(Ivars {
            rows: RefCell::default(),
            on_select: Box::new(on_select),
            quiet: Cell::new(false),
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
        let me = Self { scroll, table, source, height, most };
        me.fit(0);
        me
    }

    fn fit(&self, rows: usize) {
        let each = self.table.rowHeight() + self.table.intercellSpacing().height;
        self.height.setConstant(rows.clamp(1, self.most) as f64 * each + 20.0);
    }

    /// Calls the closure for a double click on a row.
    pub fn on_double_click(&self, f: impl Fn(usize) + 'static) {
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

    /// Replaces the rows and keeps the selection if the row still exists.
    pub fn set(&self, rows: Vec<Row>, selected: Option<usize>) {
        let i = self.source.ivars();
        let same = *i.rows.borrow() == rows;
        let count = rows.len();
        i.quiet.set(true);
        if !same {
            i.rows.replace(rows);
            self.table.reloadData();
            self.fit(count);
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
