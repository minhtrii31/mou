//! The interface: menu bar, main window, settings window, mapping editor, and setup window.

mod action;
mod art;
mod banner;
mod bind;
#[cfg(debug_assertions)]
mod load;
mod mapping;
pub mod menu;
mod pages;
mod prefs;
mod removal;
mod report;
mod scope;
pub(crate) mod setup;
#[cfg(debug_assertions)]
mod snapshots;
mod transfer;
mod undo;
mod window;

use crate::app::{App, Status, with};
use mou_core::trigger::Trigger;
use mou_core::types::{Point, SEC};
use mou_sys::runloop::{self, Timer};
use mou_sys::time;
use mou_sys::ui::{Mark, Place, StatusMenu};
pub use prefs::offer_update;
pub use setup::{AGAIN, bundle};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct Interface {
    menu: StatusMenu,
    mark: RefCell<Option<Mark>>,
    main: RefCell<Option<Rc<window::Main>>>,
    prefs: RefCell<Option<Rc<prefs::Prefs>>>,
    /// The tab and the place of the settings window when it was closed.
    prefs_left: Cell<Option<(&'static str, Option<Place>)>>,
    setup: RefCell<Option<Rc<setup::Setup>>>,
    editor: RefCell<Option<Rc<mapping::Editor>>>,
    /// When closed windows are let go.
    rest: Timer,
    /// The rule that the pages for scrolling, pointer, and buttons show.
    selected: Cell<usize>,
}

impl Default for Interface {
    fn default() -> Self {
        Self {
            menu: StatusMenu::new(menu::state, menu::switch, menu::build),
            mark: RefCell::new(None),
            main: RefCell::new(None),
            prefs: RefCell::new(None),
            prefs_left: Cell::new(None),
            setup: RefCell::new(None),
            editor: RefCell::new(None),
            rest: Timer::new(|| {
                with(|a| a.interface.forget_closed());
            }),
            selected: Cell::new(0),
        }
    }
}

impl Interface {
    pub fn selected(&self) -> usize {
        self.selected.get()
    }

    /// Saves text that is still being typed, before it could end up somewhere else.
    pub fn finish_editing(&self) {
        let (main, prefs) = (self.main.borrow().clone(), self.prefs.borrow().clone());
        main.iter().for_each(|m| m.window().finish_editing());
        prefs.iter().for_each(|p| p.window().finish_editing());
    }

    pub fn select(&self, app: &App, rule: usize) {
        // It belongs to the rule before.
        self.finish_editing();
        self.selected.set(rule);
        self.refresh(app);
    }

    pub fn refresh(&self, app: &App) {
        let config = app.config();
        self.selected.set(self.selected.get().min(config.rules.len().saturating_sub(1)));
        let status = app.status();
        self.menu.show(config.general.menu_bar_icon);
        self.menu.set_state(status == Status::Active, status.text());
        let main = self.main.borrow().clone();
        if let Some(m) = main {
            m.refresh(app);
        }
        let prefs = self.prefs.borrow().clone();
        if let Some(p) = prefs {
            p.refresh(app);
        }
        let editor = self.editor.borrow().clone();
        if let Some(e) = editor {
            e.refresh(app);
        }
        let setup = self.setup.borrow().clone();
        if let Some(s) = setup {
            s.refresh(app);
        }
    }

    /// Opens what the user needs next: the setup if something is missing or mou is new here, otherwise the main window.
    pub fn show_main(&self, app: &App) {
        let started = self.setup().is_some_and(|s| s.window().is_visible() && s.has_started());
        if started || app.is_new() && !setup::is_missing(app.status()) {
            let s = self.make_setup();
            s.start();
            s.refresh(app);
            return s.show();
        }
        self.show_window(app, None);
    }

    /// Somebody opened mou although it runs. The news can come late, so the settings that are open stay in front.
    pub fn reopen(&self, app: &App) {
        let prefs = self.prefs.borrow().clone().filter(|p| p.window().is_visible());
        let setup = self.setup().is_some_and(|s| s.window().is_visible());
        match prefs {
            // The windows come to the front in the order they have.
            Some(_) if !setup && !setup::is_missing(app.status()) => mou_sys::ui::activate(),
            _ => self.show_main(app),
        }
    }

    pub(crate) fn setup(&self) -> Option<Rc<setup::Setup>> {
        self.setup.borrow().clone()
    }

    fn make_setup(&self) -> Rc<setup::Setup> {
        // One that was closed is done. The next one starts from the beginning.
        if let Some(s) = self.setup().filter(|s| s.window().is_visible()) {
            return s;
        }
        let s = Rc::new(setup::Setup::new());
        self.setup.replace(Some(s.clone()));
        s
    }

    /// `then_main`: whether the main window comes after it.
    pub fn show_setup(&self, app: &App, then_main: bool) {
        let s = self.make_setup();
        s.to_main.set(then_main);
        s.refresh(app);
        s.show();
    }

    pub(crate) fn close_setup(&self) {
        if let Some(s) = self.setup() {
            s.window().close();
        }
    }

    /// Who has seen the first settings does not get them again.
    pub(crate) fn setup_closed(&self, app: &App) {
        if self.setup().is_some_and(|s| s.has_started()) {
            let _ = app.state.borrow_mut().change(|c| c.welcomed = true);
        }
        self.closed();
    }

    /// Keeps the windows in step with the permission: without it there is only the setup, and with it the setup goes away.
    pub fn status_changed(&self, app: &App, old: Status, new: Status) {
        let setup = self.setup().filter(|s| s.window().is_visible());
        match (setup::is_missing(old), setup::is_missing(new)) {
            (_, true) => {
                if new == Status::NeedsRestart && setup::restart_once(setup.is_some() || self.is_open()) {
                    return;
                }
                let main = self.main.borrow().clone().filter(|m| m.window().is_visible());
                if setup.is_none() {
                    self.show_setup(app, main.is_some());
                }
                if let Some(m) = main {
                    self.close_editor();
                    self.remember_window(app);
                    m.window().close();
                }
            }
            (true, false) => {
                let Some(s) = setup else { return };
                s.close_system_settings();
                if app.is_new() {
                    s.start();
                    s.refresh(app);
                    return s.show();
                }
                s.window().close();
                if s.to_main.get() {
                    self.show_window(app, None);
                }
            }
            _ => {}
        }
    }

    /// The settings window closes. Opened again, it is at the same place.
    pub(crate) fn prefs_closed(&self) {
        if let Some(p) = &*self.prefs.borrow() {
            self.prefs_left.set(Some((p.current(), p.window().place())));
        }
        self.closed();
    }

    /// Lets go of closed windows, because they take far more memory than everything else in mou, and they are made
    /// anew in a moment. Not at once: a window still needs its parts while it closes, and it may be opened again.
    pub(crate) fn closed(&self) {
        self.rest.set(Some(time::now() + SEC));
    }

    fn forget_closed(&self) {
        // Out of the cells first, because a window may call back while it goes.
        let main = self.main.borrow_mut().take_if(|m| !m.window().is_open());
        let prefs = self.prefs.borrow_mut().take_if(|p| !p.window().is_open());
        let setup = self.setup.borrow_mut().take_if(|s| !s.window().is_open());
        runloop::tidily(|| drop((main, prefs, setup)));
    }

    /// Whether the user sees how an update goes on.
    pub(crate) fn shows_updates(&self) -> bool {
        self.prefs.borrow().as_ref().is_some_and(|p| p.window().is_visible() && p.current() == "updates")
    }

    /// Whether the main window is on screen.
    fn is_open(&self) -> bool {
        self.main.borrow().as_ref().is_some_and(|m| m.window().is_visible())
    }

    /// Opens the main window, at a page or where the user left it. Without the permission there is nothing to do there yet.
    pub fn show_window(&self, app: &App, page: Option<&str>) {
        if setup::is_missing(app.status()) {
            return self.show_setup(app, true);
        }
        let known = self.main.borrow().clone();
        let m = known.unwrap_or_else(|| {
            let m = Rc::new(window::Main::new());
            m.restore(&app.state.borrow().content().window);
            self.main.replace(Some(m.clone()));
            m
        });
        m.show(app, page);
    }

    /// Opens the settings of mou itself, at a tab or the one that was open last.
    pub fn show_settings(&self, app: &App, tab: Option<&str>) {
        let known = self.prefs.borrow().clone();
        let old = self.prefs_left.get().filter(|_| known.is_none());
        let p = known.unwrap_or_else(|| {
            let p = Rc::new(prefs::Prefs::new());
            self.prefs.replace(Some(p.clone()));
            p
        });
        if let Some(place) = old.and_then(|o| o.1) {
            p.window().put(place);
        }
        p.show(app, tab.or(old.map(|o| o.0)));
    }

    /// Writes down how the main window is, so that it opens the same way after a restart.
    pub fn remember_window(&self, app: &App) {
        let Some(m) = self.main.borrow().clone() else { return };
        let left = m.left_as();
        // Losing this is no reason to disturb anybody.
        let _ = app.state.borrow_mut().change(|c| c.window = left);
    }

    /// The page that is open, if the main window is.
    pub(crate) fn open_page(&self) -> Option<&'static str> {
        self.main.borrow().as_ref().filter(|m| m.window().is_visible()).map(|m| m.current())
    }

    /// `None` while there is no window with a sidebar.
    pub(crate) fn is_sidebar_hidden(&self) -> Option<bool> {
        self.main.borrow().as_ref().filter(|m| m.window().is_visible()).map(|m| m.is_sidebar_hidden())
    }

    pub(crate) fn hide_sidebar(&self, hide: bool) {
        let m = self.main.borrow().clone();
        if let Some(m) = m {
            m.hide_sidebar(hide);
        }
    }

    /// Opens the sheet that edits a mapping, on top of the main window.
    pub(crate) fn edit_mapping(&self, app: &App, what: &mapping::Edit) {
        self.close_editor();
        let Some(m) = self.main.borrow().clone() else { return };
        let e = Rc::new(mapping::Editor::new(app, self.selected.get(), what));
        self.editor.replace(Some(e.clone()));
        e.show(m.window());
    }

    /// Builds everything again in the current language and opens the same page.
    pub fn retranslate(&self, app: &App) {
        self.close_editor();
        self.remember_window(app);
        let main = self.main.borrow_mut().take();
        if let Some(old) = main.filter(|m| m.window().is_visible()) {
            self.show_window(app, None);
            old.window().close();
        }
        let prefs = self.prefs.borrow_mut().take();
        if let Some(old) = prefs.filter(|p| p.window().is_visible()) {
            self.show_settings(app, Some(old.current()));
            self.prefs.borrow().iter().for_each(|new| new.window().take_top_of(old.window()));
            old.window().close();
        }
        let setup = self.setup.borrow_mut().take();
        if let Some(old) = setup.filter(|s| s.window().is_visible()) {
            let new = Rc::new(setup::Setup::new());
            new.follow(&old);
            new.refresh(app);
            new.show();
            // Closing the old one must not look like the end of the setup.
            old.window().on_close(|| ());
            old.window().close();
            self.setup.replace(Some(new));
        }
        self.refresh(app);
    }

    pub(crate) fn close_editor(&self) {
        let e = self.editor.borrow_mut().take();
        if let Some(e) = e {
            e.close();
        }
    }

    pub fn captured(&self, t: &Trigger) {
        let e = self.editor.borrow().clone();
        if let Some(e) = e {
            e.captured(t);
        }
    }

    pub fn show_latency(&self, l: &crate::threads::latency::Summary) {
        let s = self.main.borrow().clone();
        if let Some(s) = s {
            s.show_latency(l);
        }
    }

    pub fn show_traces(&self, app: &App) {
        let s = self.main.borrow().clone();
        if let Some(s) = s {
            s.show_traces(app);
        }
    }

    /// Shows where auto scroll started.
    pub fn mark(&self, p: Option<Point>) {
        self.mark.borrow_mut().get_or_insert_with(Mark::new).show(p);
    }
}
