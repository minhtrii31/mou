//! A settings window: a toolbar with tabs, and a window that is as high as the open one.

use super::layout::pin;
use super::{Tab, View, Window, commit_typing, mtm, ns};
use crate::guard::guard;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSImage, NSLayoutConstraint, NSTabView, NSTabViewController, NSTabViewControllerTabStyle, NSTabViewItem,
    NSView, NSViewController, NSViewControllerTransitionOptions, NSWindowToolbarStyle,
};
use objc2_foundation::NSEdgeInsets;
use std::cell::RefCell;

type OnTab = Box<dyn Fn(&'static str)>;

struct Ivars {
    ids: Vec<&'static str>,
    on_tab: RefCell<Option<OnTab>>,
}

define_class!(
    // SAFETY: NSTabViewController may be subclassed, and the class does not implement Drop.
    #[unsafe(super(NSTabViewController))]
    #[thread_kind = MainThreadOnly]
    #[name = "MouTabs"]
    #[ivars = Ivars]
    struct Controller;

    // SAFETY: the signatures are the ones of NSTabViewController's methods.
    impl Controller {
        #[unsafe(method(tabView:willSelectTabViewItem:))]
        fn will_select(&self, tabs: &NSTabView, item: Option<&NSTabViewItem>) {
            // What is being typed belongs to the tab that is about to go.
            guard((), || commit_typing(tabs.window()));
            // SAFETY: passes the call on with the same signature.
            let () = unsafe { msg_send![super(self), tabView: tabs, willSelectTabViewItem: item] };
        }

        #[unsafe(method(tabView:didSelectTabViewItem:))]
        fn did_select(&self, tabs: &NSTabView, item: Option<&NSTabViewItem>) {
            // SAFETY: passes the call on with the same signature.
            let () = unsafe { msg_send![super(self), tabView: tabs, didSelectTabViewItem: item] };
            guard((), || {
                if let (Some(w), Some(i)) = (tabs.window(), item) {
                    w.setTitle(&i.label());
                }
                let id = usize::try_from(self.selectedTabViewItemIndex()).ok();
                let id = id.and_then(|i| self.ivars().ids.get(i).copied());
                if let (Some(id), Some(f)) = (id, &*self.ivars().on_tab.borrow()) {
                    f(id);
                }
            });
        }
    }
);

/// The settings window.
#[derive(Clone)]
pub struct Tabs {
    window: Window,
    tabs: Retained<Controller>,
    panes: Vec<Retained<NSView>>,
}

impl Tabs {
    pub fn new(width: f64, panes: Vec<(Tab, View)>) -> Self {
        let first = panes.first().map(|p| p.0.title.clone()).unwrap_or_default();
        let c = Controller::alloc(mtm())
            .set_ivars(Ivars { ids: panes.iter().map(|p| p.0.id).collect(), on_tab: RefCell::new(None) });
        // SAFETY: NSTabViewController's `init` has this signature.
        let c: Retained<Controller> = unsafe { msg_send![super(c), init] };
        c.setTabStyle(NSTabViewControllerTabStyle::Toolbar);
        c.setTransitionOptions(NSViewControllerTransitionOptions::empty());
        let mut views = Vec::new();
        for (tab, content) in panes {
            let v = NSView::new(mtm());
            pin(&v, &content.0, NSEdgeInsets { top: 20.0, left: 20.0, bottom: 24.0, right: 20.0 }, true);
            let w: Retained<NSLayoutConstraint> = v.widthAnchor().constraintEqualToConstant(width);
            w.setActive(true);
            let pane = NSViewController::new(mtm());
            pane.setTitle(Some(&ns(&tab.title)));
            pane.setView(&v);
            let item = NSTabViewItem::tabViewItemWithViewController(&pane);
            item.setLabel(&ns(&tab.title));
            item.setImage(
                NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(tab.symbol), None).as_deref(),
            );
            c.addTabViewItem(&item);
            views.push(v);
        }
        let window = Window::new(&first, (width, 400.0), false);
        let w = window.raw();
        w.setContentViewController(Some(&c));
        w.setToolbarStyle(NSWindowToolbarStyle::Preference);
        let me = Self { window, tabs: c, panes: views };
        me.fit();
        me.window.raw().center();
        me
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    /// Called with the ID of a tab when it opens.
    pub fn on_tab(&self, f: impl Fn(&'static str) + 'static) {
        self.tabs.ivars().on_tab.replace(Some(Box::new(f)));
    }

    pub fn current(&self) -> &'static str {
        let i = usize::try_from(self.tabs.selectedTabViewItemIndex()).unwrap_or(0);
        self.tabs.ivars().ids.get(i).copied().unwrap_or_default()
    }

    pub fn select(&self, id: &str) {
        if let Some(i) = self.tabs.ivars().ids.iter().position(|x| *x == id)
            && self.tabs.selectedTabViewItemIndex() != i as isize
        {
            self.tabs.setSelectedTabViewItemIndex(i as isize);
        }
    }

    /// Makes the window as high as the open tab. Its title bar stays where it is.
    pub fn fit(&self) {
        let i = usize::try_from(self.tabs.selectedTabViewItemIndex()).unwrap_or(0);
        let Some(v) = self.panes.get(i) else { return };
        self.window.fit_to(v.fittingSize());
    }
}
