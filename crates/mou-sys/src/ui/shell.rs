//! The main window: a sidebar with pages, a toolbar, and the page itself.

use super::layout::pin;
use super::{Tab, Target, View, Window, attach, mtm, ns};
use crate::guard::guard;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSColor, NSControlTextEditingDelegate, NSFont, NSFontWeightSemibold, NSImage,
    NSImageSymbolConfiguration, NSImageView, NSScrollView, NSSplitViewController, NSSplitViewItem,
    NSSplitViewItemAccessoryViewController, NSTableCellView, NSTableColumn, NSTableView,
    NSTableViewDataSource, NSTableViewDelegate, NSTableViewRowSizeStyle, NSTableViewStyle, NSTextField,
    NSToolbar, NSToolbarDelegate, NSToolbarDisplayMode, NSToolbarFlexibleSpaceItemIdentifier, NSToolbarItem,
    NSToolbarSidebarTrackingSeparatorItemIdentifier, NSView, NSViewController, NSWindowStyleMask,
    NSWindowToolbarStyle,
};
use objc2_foundation::{
    NSArray, NSEdgeInsets, NSIndexSet, NSInteger, NSNotification, NSObject, NSObjectProtocol, NSString,
};
use std::cell::{Cell, RefCell};

/// Called with the ID of a page.
type OnPage = Box<dyn Fn(&'static str)>;

/// Something in the toolbar.
pub struct Tool {
    pub id: &'static str,
    pub title: String,
    pub kind: ToolKind,
}

pub enum ToolKind {
    /// A control, for example a popup.
    Control(View),
    Button {
        symbol: &'static str,
        run: Box<dyn Fn()>,
    },
}

enum Entry {
    Header(String),
    Page(Tab),
}

struct Ivars {
    entries: Vec<Entry>,
    tools: Vec<(&'static str, Retained<NSToolbarItem>)>,
    on_page: RefCell<Option<OnPage>>,
    /// Set while the program itself changes the selection.
    quiet: Cell<bool>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and the class does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouShellSource"]
    #[ivars = Ivars]
    struct Source;

    // SAFETY: NSObjectProtocol has no rules to follow.
    unsafe impl NSObjectProtocol for Source {}

    // SAFETY: the method has the signature of the protocol.
    unsafe impl NSTableViewDataSource for Source {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn count(&self, _: &NSTableView) -> NSInteger {
            self.ivars().entries.len() as NSInteger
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
            guard(None, || {
                Some(match self.ivars().entries.get(usize::try_from(row).ok()?)? {
                    Entry::Header(t) => header_cell(t),
                    Entry::Page(t) => page_cell(t),
                })
            })
        }

        #[unsafe(method(tableView:heightOfRow:))]
        fn height(&self, _: &NSTableView, row: NSInteger) -> f64 {
            match self.entry(row) {
                Some(Entry::Header(_)) => HEADER,
                _ => ROW,
            }
        }

        #[unsafe(method(tableView:isGroupRow:))]
        fn is_group(&self, _: &NSTableView, row: NSInteger) -> bool {
            matches!(self.entry(row), Some(Entry::Header(_)))
        }

        #[unsafe(method(tableView:shouldSelectRow:))]
        fn selectable(&self, _: &NSTableView, row: NSInteger) -> bool {
            matches!(self.entry(row), Some(Entry::Page(_)))
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selected(&self, n: &NSNotification) {
            guard((), || {
                if self.ivars().quiet.get() {
                    return;
                }
                let Some(t) = n.object().and_then(|o| o.downcast::<NSTableView>().ok()) else { return };
                if let (Some(Entry::Page(p)), Some(f)) =
                    (self.entry(t.selectedRow()), &*self.ivars().on_page.borrow())
                {
                    f(p.id);
                }
            });
        }
    }

    // SAFETY: the methods have the signatures of the protocol.
    unsafe impl NSToolbarDelegate for Source {
        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn item(&self, _: &NSToolbar, id: &NSString, _: bool) -> Option<Retained<NSToolbarItem>> {
            let id = id.to_string();
            self.ivars().tools.iter().find(|t| t.0 == id).map(|t| t.1.clone())
        }

        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn default_items(&self, _: &NSToolbar) -> Retained<NSArray<NSString>> {
            self.ids()
        }

        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed_items(&self, _: &NSToolbar) -> Retained<NSArray<NSString>> {
            self.ids()
        }
    }
);

impl Source {
    fn entry(&self, row: NSInteger) -> Option<&Entry> {
        self.ivars().entries.get(usize::try_from(row).ok()?)
    }

    fn ids(&self) -> Retained<NSArray<NSString>> {
        // SAFETY: reads constants of the framework.
        let mut ids = unsafe {
            vec![
                ns_copy(NSToolbarSidebarTrackingSeparatorItemIdentifier),
                ns_copy(NSToolbarFlexibleSpaceItemIdentifier),
            ]
        };
        ids.extend(self.ivars().tools.iter().map(|t| ns(t.0)));
        NSArray::from_retained_slice(&ids)
    }
}

fn ns_copy(s: &NSString) -> Retained<NSString> {
    ns(&s.to_string())
}

fn header_cell(title: &str) -> Retained<NSView> {
    let cell = NSTableCellView::new(mtm());
    let l = NSTextField::labelWithString(&ns(title), mtm());
    // SAFETY: reads a constant of the framework.
    l.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe { NSFontWeightSemibold })));
    l.setTextColor(Some(&NSColor::secondaryLabelColor()));
    l.setTranslatesAutoresizingMaskIntoConstraints(false);
    cell.addSubview(&l);
    // SAFETY: the label is a subview of the cell, which keeps it alive.
    unsafe { cell.setTextField(Some(&l)) };
    for c in [
        // Above the symbols.
        l.leadingAnchor().constraintEqualToAnchor_constant(&cell.leadingAnchor(), 20.0),
        l.trailingAnchor().constraintLessThanOrEqualToAnchor(&cell.trailingAnchor()),
        // Close to its own pages, away from the group above.
        l.bottomAnchor().constraintEqualToAnchor_constant(&cell.bottomAnchor(), -6.0),
    ] {
        c.setActive(true);
    }
    Retained::into_super(cell)
}

fn page_cell(t: &Tab) -> Retained<NSView> {
    let cell = NSTableCellView::new(mtm());
    let i = NSImageView::new(mtm());
    i.setImage(NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(t.symbol), None).as_deref());
    i.setSymbolConfiguration(Some(&NSImageSymbolConfiguration::configurationWithPointSize_weight(15.0, 0.0)));
    i.setAccessibilityElement(false);
    let l = NSTextField::labelWithString(&ns(&t.title), mtm());
    l.setFont(Some(&NSFont::systemFontOfSize(14.0)));
    l.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
    i.setTranslatesAutoresizingMaskIntoConstraints(false);
    l.setTranslatesAutoresizingMaskIntoConstraints(false);
    cell.addSubview(&i);
    cell.addSubview(&l);
    // SAFETY: both are subviews of the cell, which keeps them alive.
    unsafe {
        cell.setImageView(Some(&i));
        cell.setTextField(Some(&l));
    }
    for c in [
        i.centerXAnchor().constraintEqualToAnchor_constant(&cell.leadingAnchor(), 13.0),
        i.centerYAnchor().constraintEqualToAnchor(&cell.centerYAnchor()),
        l.leadingAnchor().constraintEqualToAnchor_constant(&cell.leadingAnchor(), 34.0),
        l.trailingAnchor().constraintLessThanOrEqualToAnchor_constant(&cell.trailingAnchor(), -2.0),
        l.centerYAnchor().constraintEqualToAnchor(&cell.centerYAnchor()),
    ] {
        c.setActive(true);
    }
    Retained::into_super(cell)
}

const SIDEBAR: f64 = 228.0;
const ROW: f64 = 32.0;
const HEADER: f64 = 26.0;

/// The main window.
#[derive(Clone)]
pub struct Shell {
    window: Window,
    table: Retained<NSTableView>,
    source: Retained<Source>,
    content: Retained<NSView>,
}

impl Shell {
    /// `footer` stays at the bottom of the sidebar.
    pub fn new(size: (f64, f64), groups: Vec<(String, Vec<Tab>)>, footer: &View, tools: Vec<Tool>) -> Self {
        let window = Window::new("mou", size, true);
        let w = window.raw();
        w.setStyleMask(w.styleMask() | NSWindowStyleMask::FullSizeContentView);

        let entries = groups
            .into_iter()
            .flat_map(|(title, pages)| {
                std::iter::once(Entry::Header(title)).chain(pages.into_iter().map(Entry::Page))
            })
            .collect();
        let tools = tools.into_iter().map(|t| (t.id, tool_item(t))).collect();
        let source = Source::alloc(mtm()).set_ivars(Ivars {
            entries,
            tools,
            on_page: RefCell::new(None),
            quiet: Cell::new(false),
        });
        // SAFETY: NSObject's `init` has this signature.
        let source: Retained<Source> = unsafe { msg_send![super(source), init] };

        let table = NSTableView::new(mtm());
        table.setStyle(NSTableViewStyle::SourceList);
        table.setHeaderView(None);
        table.setAllowsEmptySelection(false);
        table.setFloatsGroupRows(false);
        // The sizes that macOS offers are too tight for so few pages.
        table.setRowSizeStyle(NSTableViewRowSizeStyle::Custom);
        table.setIntercellSpacing(objc2_foundation::NSSize::new(0.0, 0.0));
        table.setAccessibilityLabel(Some(&ns(mou_core::text::t("Pages"))));
        let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm()), &ns("page"));
        table.addTableColumn(&column);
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

        let side = NSViewController::new(mtm());
        side.setView(&scroll);
        let side = NSSplitViewItem::sidebarWithViewController(&side);
        side.setMinimumThickness(SIDEBAR);
        side.setMaximumThickness(SIDEBAR + 60.0);
        side.setCanCollapse(false);
        side.setCanCollapseFromWindowResize(false);
        let foot = NSSplitViewItemAccessoryViewController::new(mtm());
        let holder = NSView::new(mtm());
        pin(&holder, &footer.0, NSEdgeInsets { top: 10.0, left: 12.0, bottom: 14.0, right: 8.0 }, true);
        foot.setView(&holder);
        side.addBottomAlignedAccessoryViewController(&foot);

        let content = NSView::new(mtm());
        let main = NSViewController::new(mtm());
        main.setView(&content);
        let main = NSSplitViewItem::splitViewItemWithViewController(&main);
        main.setMinimumThickness(560.0);

        let split = NSSplitViewController::new(mtm());
        split.addSplitViewItem(&side);
        split.addSplitViewItem(&main);
        w.setContentViewController(Some(&split));
        w.setContentSize(objc2_foundation::NSSize::new(size.0, size.1));
        w.center();

        let bar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm()), &ns("mou-main"));
        bar.setDelegate(Some(ProtocolObject::from_ref(&*source)));
        bar.setAllowsUserCustomization(false);
        bar.setAutosavesConfiguration(false);
        bar.setDisplayMode(NSToolbarDisplayMode::IconOnly);
        w.setToolbar(Some(&bar));
        w.setToolbarStyle(NSWindowToolbarStyle::Unified);
        table.reloadData();
        Self { window, table, source, content }
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    pub fn on_page(&self, f: impl Fn(&'static str) + 'static) {
        self.source.ivars().on_page.replace(Some(Box::new(f)));
    }

    /// Shows a page, which should be a scroller.
    pub fn show_page(&self, t: &Tab, page: &View) {
        let i = self.source.ivars();
        let at = i.entries.iter().position(|e| matches!(e, Entry::Page(p) if p.id == t.id));
        if let Some(at) = at {
            i.quiet.set(true);
            self.table.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(at), false);
            i.quiet.set(false);
        }
        self.window.raw().setTitle(&ns(&t.title));
        let same = self.content.subviews().iter().any(|v| v == page.0);
        if !same {
            for v in &self.content.subviews() {
                v.removeFromSuperview();
            }
            pin(&self.content, &page.0, NSEdgeInsets { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0 }, true);
        }
    }

    pub fn show_tool(&self, id: &str, visible: bool, enabled: bool) {
        if let Some((_, item)) = self.source.ivars().tools.iter().find(|t| t.0 == id) {
            item.setHidden(!visible);
            item.setEnabled(enabled);
        }
    }
}

fn tool_item(t: Tool) -> Retained<NSToolbarItem> {
    let i = NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(mtm()), &ns(t.id));
    i.setLabel(&ns(&t.title));
    i.setToolTip(Some(&ns(&t.title)));
    match t.kind {
        ToolKind::Control(v) => i.setView(Some(&v.0)),
        ToolKind::Button { symbol, run } => {
            i.setImage(
                NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(symbol), Some(&ns(&t.title)))
                    .as_deref(),
            );
            i.setBordered(true);
            i.setAutovalidates(false);
            let target = Target::new(run);
            // SAFETY: the target implements the selector, and `attach` keeps it alive.
            unsafe {
                i.setTarget(Some(&target));
                i.setAction(Some(sel!(fire:)));
            }
            attach(&i, &target);
        }
    }
    i
}

/// A round sign in a color with a white symbol, as in System Settings.
pub fn badge(symbol: &str, tint: super::Ink, size: f64) -> View {
    let b = objc2_app_kit::NSBox::new(mtm());
    b.setBoxType(objc2_app_kit::NSBoxType::Custom);
    b.setBorderWidth(0.0);
    b.setCornerRadius(size * 0.26);
    b.setFillColor(&tint.color());
    b.setTitlePosition(objc2_app_kit::NSTitlePosition::NoTitle);
    b.setContentViewMargins(objc2_foundation::NSSize::new(0.0, 0.0));
    let i = NSImageView::new(mtm());
    let c = objc2_app_kit::NSImageSymbolConfiguration::configurationWithPointSize_weight(size * 0.52, 0.2);
    i.setImage(
        NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(symbol), None)
            .and_then(|i| i.imageWithSymbolConfiguration(&c))
            .as_deref(),
    );
    i.setContentTintColor(Some(&NSColor::whiteColor()));
    i.setAccessibilityElement(false);
    let inner = NSView::new(mtm());
    i.setTranslatesAutoresizingMaskIntoConstraints(false);
    inner.addSubview(&i);
    for c in [
        i.centerXAnchor().constraintEqualToAnchor(&inner.centerXAnchor()),
        i.centerYAnchor().constraintEqualToAnchor(&inner.centerYAnchor()),
        b.widthAnchor().constraintEqualToConstant(size),
        b.heightAnchor().constraintEqualToConstant(size),
    ] {
        c.setActive(true);
    }
    b.setContentView(Some(&inner));
    View(Retained::into_super(b))
}
