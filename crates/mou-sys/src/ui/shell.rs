//! The main window: a sidebar with pages, a toolbar, and the page itself.

use super::controls::{font, symbol_image};
use super::layout::{edges, pin};
use super::table::Cell;
use super::{Ink, Style, Tab, Target, View, Window, attach, mtm, ns};
use crate::guard::guard;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAnimatablePropertyContainer, NSControlTextEditingDelegate, NSImage, NSImageView,
    NSLayoutConstraint, NSLineBreakMode, NSScrollView, NSSplitView, NSSplitViewController, NSSplitViewItem,
    NSSplitViewItemAccessoryViewController, NSTableColumn, NSTableView, NSTableViewDataSource,
    NSTableViewDelegate, NSTableViewRowSizeStyle, NSTableViewStyle, NSTextField, NSToolbar,
    NSToolbarDelegate, NSToolbarDisplayMode, NSToolbarFlexibleSpaceItemIdentifier, NSToolbarItem,
    NSToolbarSidebarTrackingSeparatorItemIdentifier, NSToolbarToggleSidebarItemIdentifier, NSView,
    NSViewController, NSWindowStyleMask, NSWindowToolbarStyle,
};
use objc2_foundation::{
    NSArray, NSEdgeInsets, NSIndexSet, NSInteger, NSNotification, NSObject, NSObjectProtocol, NSString,
};
use std::cell::{Cell as Flag, RefCell};
use std::rc::Rc;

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
    quiet: Flag<bool>,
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
                ns_copy(NSToolbarToggleSidebarItemIdentifier),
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

fn cell_with(label: &NSTextField, symbol: Option<&NSImageView>) -> Retained<Cell> {
    let cell = Cell::new(Ink::Accent);
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    label.setTranslatesAutoresizingMaskIntoConstraints(false);
    cell.addSubview(label);
    // SAFETY: the label is a subview of the cell, which keeps it alive.
    unsafe { cell.setTextField(Some(label)) };
    let mut all = vec![
        label.centerYAnchor().constraintEqualToAnchor(&cell.centerYAnchor()),
        label.trailingAnchor().constraintLessThanOrEqualToAnchor_constant(&cell.trailingAnchor(), -2.0),
    ];
    match symbol {
        Some(i) => {
            i.setTranslatesAutoresizingMaskIntoConstraints(false);
            cell.addSubview(i);
            // SAFETY: the image is a subview of the cell, which keeps it alive.
            unsafe { cell.setImageView(Some(i)) };
            all.extend([
                i.centerXAnchor().constraintEqualToAnchor_constant(&cell.leadingAnchor(), 13.0),
                i.centerYAnchor().constraintEqualToAnchor(&cell.centerYAnchor()),
                label.leadingAnchor().constraintEqualToAnchor_constant(&cell.leadingAnchor(), 31.0),
            ]);
        }
        None => all.push(label.leadingAnchor().constraintEqualToAnchor_constant(&cell.leadingAnchor(), 4.0)),
    }
    all.iter().for_each(|c| c.setActive(true));
    cell.paint();
    cell
}

/// The table gives a header its look.
fn header_cell(title: &str) -> Retained<NSView> {
    let l = NSTextField::labelWithString(&ns(title), mtm());
    Retained::into_super(Retained::into_super(cell_with(&l, None)))
}

fn page_cell(t: &Tab) -> Retained<NSView> {
    let l = NSTextField::labelWithString(&ns(&t.title), mtm());
    l.setFont(Some(&font(Style::Body)));
    let i = NSImageView::new(mtm());
    i.setImage(symbol_image(t.symbol, 15.0).as_deref());
    i.setAccessibilityElement(false);
    Retained::into_super(Retained::into_super(cell_with(&l, Some(&i))))
}

/// The sidebar can be made narrower and wider within these limits, or be hidden.
const SIDEBAR: (f64, f64) = (190.0, 280.0);
const SIDEBAR_AT_FIRST: f64 = 212.0;
/// Narrower than this, a page has no room for its longest rows.
const PAGE: f64 = 580.0;
const LOWEST: f64 = 480.0;

/// The main window.
#[derive(Clone)]
pub struct Shell {
    window: Window,
    table: Retained<NSTableView>,
    source: Retained<Source>,
    content: Retained<NSView>,
    side: Retained<NSSplitViewItem>,
    split: Retained<NSSplitView>,
    pages: Rc<RefCell<Vec<Kept>>>,
}

/// A page that has been open. It stays in the window, because taking it out and putting it back makes macOS lay out all of it
/// again. While hidden it keeps its size, so that it costs nothing when the window changes.
#[derive(Clone)]
struct Kept {
    view: Retained<NSView>,
    follows: [Retained<NSLayoutConstraint>; 2],
    /// Width and height.
    keeps: [Retained<NSLayoutConstraint>; 2],
}

impl Kept {
    fn new(content: &NSView, view: &NSView) -> Self {
        let none = NSEdgeInsets { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0 };
        let [top, left, bottom, right] = edges(content, view, none, true);
        [&top, &left, &bottom, &right].iter().for_each(|c| c.setActive(true));
        let keeps = [view.widthAnchor(), view.heightAnchor()].map(|a| a.constraintEqualToConstant(0.0));
        Self { view: view.retain(), follows: [bottom, right], keeps }
    }

    fn show(&self, on: bool) {
        if self.view.isHidden() != on {
            return;
        }
        let size = self.view.frame().size;
        let (old, new) = if on { (&self.keeps, &self.follows) } else { (&self.follows, &self.keeps) };
        old.iter().for_each(|c| c.setActive(false));
        if !on {
            self.keeps[0].setConstant(size.width);
            self.keeps[1].setConstant(size.height);
        }
        new.iter().for_each(|c| c.setActive(true));
        self.view.setHidden(!on);
    }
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
            quiet: Flag::new(false),
        });
        // SAFETY: NSObject's `init` has this signature.
        let source: Retained<Source> = unsafe { msg_send![super(source), init] };

        let table = NSTableView::new(mtm());
        table.setStyle(NSTableViewStyle::SourceList);
        table.setHeaderView(None);
        table.setAllowsEmptySelection(false);
        table.setFloatsGroupRows(false);
        // The user chooses the size of all sidebars in System Settings.
        table.setRowSizeStyle(NSTableViewRowSizeStyle::Default);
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
        side.setMinimumThickness(SIDEBAR.0);
        side.setMaximumThickness(SIDEBAR.1);
        side.setCanCollapse(true);
        let foot = NSSplitViewItemAccessoryViewController::new(mtm());
        let holder = NSView::new(mtm());
        pin(&holder, &footer.0, NSEdgeInsets { top: 10.0, left: 4.0, bottom: 14.0, right: 2.0 }, true);
        foot.setView(&holder);
        side.addBottomAlignedAccessoryViewController(&foot);

        let content = NSView::new(mtm());
        let main = NSViewController::new(mtm());
        main.setView(&content);
        let main = NSSplitViewItem::splitViewItemWithViewController(&main);
        main.setMinimumThickness(PAGE);

        let split = NSSplitViewController::new(mtm());
        split.addSplitViewItem(&side);
        split.addSplitViewItem(&main);
        w.setContentViewController(Some(&split));
        w.setContentSize(objc2_foundation::NSSize::new(size.0, size.1));
        window.min_size(SIDEBAR.0 + PAGE, LOWEST);
        w.center();

        let bar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm()), &ns("mou-main"));
        bar.setDelegate(Some(ProtocolObject::from_ref(&*source)));
        bar.setAllowsUserCustomization(false);
        bar.setAutosavesConfiguration(false);
        bar.setDisplayMode(NSToolbarDisplayMode::IconOnly);
        w.setToolbar(Some(&bar));
        w.setToolbarStyle(NSWindowToolbarStyle::Unified);
        table.reloadData();
        w.setInitialFirstResponder(Some(&table));
        let me =
            Self { window, table, source, content, side, split: split.splitView(), pages: Rc::default() };
        me.set_sidebar_width(SIDEBAR_AT_FIRST);
        me
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    pub fn on_page(&self, f: impl Fn(&'static str) + 'static) {
        self.source.ivars().on_page.replace(Some(Box::new(f)));
    }

    /// Shows a page, which should be a scroller. Returns whether another one was there before.
    pub fn show_page(&self, t: &Tab, page: &View) -> bool {
        let i = self.source.ivars();
        let at = i.entries.iter().position(|e| matches!(e, Entry::Page(p) if p.id == t.id));
        if let Some(at) = at {
            i.quiet.set(true);
            self.table.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(at), false);
            i.quiet.set(false);
        }
        self.window.raw().setTitle(&ns(&t.title));
        // AppKit may call back, so nothing stays borrowed.
        let kept = self.pages.borrow().clone();
        let old = kept.iter().find(|k| k.view == page.0);
        if old.is_some_and(|k| !k.view.isHidden()) {
            return false;
        }
        kept.iter().for_each(|k| k.show(false));
        if let Some(k) = old {
            k.show(true);
        } else {
            let new = Kept::new(&self.content, &page.0);
            self.pages.borrow_mut().push(new);
        }
        page.appear();
        true
    }

    pub fn is_sidebar_hidden(&self) -> bool {
        self.side.isCollapsed()
    }

    pub fn hide_sidebar(&self, hide: bool) {
        if hide != self.is_sidebar_hidden() {
            if self.window.is_visible() && super::animation_allowed() {
                self.side.animator().setCollapsed(hide);
            } else {
                self.side.setCollapsed(hide);
            }
        }
    }

    /// Below the name of the page. An empty text takes no room.
    pub fn set_subtitle(&self, text: &str) {
        self.window.raw().setSubtitle(&ns(text));
    }

    /// `None` while the sidebar is hidden.
    pub fn sidebar_width(&self) -> Option<f64> {
        (!self.is_sidebar_hidden()).then(|| self.side.viewController(mtm()).view().frame().size.width)
    }

    /// Within the limits, however large the number is.
    pub fn set_sidebar_width(&self, width: f64) {
        self.window.raw().layoutIfNeeded();
        self.split.setPosition_ofDividerAtIndex(width.clamp(SIDEBAR.0, SIDEBAR.1), 0);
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
