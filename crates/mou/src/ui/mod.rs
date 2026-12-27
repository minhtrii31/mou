//! The interface: menu bar, settings window, mapping editor, and setup window.

mod action;
mod art;
mod bind;
mod mapping;
pub mod menu;
mod pages;
mod removal;
mod settings;
mod setup;
mod transfer;

use crate::app::{App, Status};
use mou_core::trigger::Trigger;
use mou_core::types::Point;
use mou_sys::ui::{Item, Mark, StatusMenu};
pub use pages::general::offer_update;
pub use setup::bundle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct Interface {
    menu: StatusMenu,
    mark: RefCell<Option<Mark>>,
    settings: RefCell<Option<Rc<settings::Settings>>>,
    setup: RefCell<Option<Rc<setup::Setup>>>,
    editor: RefCell<Option<Rc<mapping::Editor>>>,
    /// The rule that the pages for scrolling, pointer, and buttons show.
    selected: Cell<usize>,
}

impl Interface {
    pub fn new(build: impl Fn() -> Vec<Item> + 'static) -> Self {
        Self {
            menu: StatusMenu::new(build),
            mark: RefCell::new(None),
            settings: RefCell::new(None),
            setup: RefCell::new(None),
            editor: RefCell::new(None),
            selected: Cell::new(0),
        }
    }

    pub fn selected(&self) -> usize {
        self.selected.get()
    }

    pub fn select(&self, app: &App, rule: usize) {
        // Text that is still being typed belongs to the rule before.
        let settings = self.settings.borrow().clone();
        if let Some(s) = settings {
            s.window().finish_editing();
        }
        self.selected.set(rule);
        self.refresh(app);
    }

    pub fn refresh(&self, app: &App) {
        let count = app.config().rules.len();
        self.selected.set(self.selected.get().min(count.saturating_sub(1)));
        let status = app.status();
        self.menu.set_state(status == Status::Active, status.text());
        let settings = self.settings.borrow().clone();
        if let Some(s) = settings {
            s.refresh(app);
        }
        let setup = self.setup.borrow().clone();
        if let Some(s) = setup {
            s.refresh(app);
        }
    }

    /// Opens what the user needs next: the setup if something is missing, otherwise the settings.
    pub fn show_main(&self, app: &App) {
        match app.status() {
            Status::NoPermission | Status::NeedsRestart => self.show_setup(app),
            _ => self.show_settings(app, None),
        }
    }

    pub fn show_setup(&self, app: &App) {
        let s = self.setup.borrow_mut().get_or_insert_with(|| Rc::new(setup::Setup::new())).clone();
        s.refresh(app);
        s.show();
    }

    pub fn show_settings(&self, app: &App, page: Option<&str>) {
        let s = self.settings.borrow_mut().get_or_insert_with(|| Rc::new(settings::Settings::new())).clone();
        s.show(app, page);
    }

    /// Opens the sheet that edits a mapping, on top of the main window.
    pub(crate) fn edit_mapping(&self, app: &App, what: &mapping::Edit) {
        self.close_editor();
        let Some(s) = self.settings.borrow().clone() else { return };
        let e = Rc::new(mapping::Editor::new(app, self.selected.get(), what));
        self.editor.replace(Some(e.clone()));
        e.show(s.window());
    }

    /// Builds everything again in the current language and opens the same page.
    pub fn retranslate(&self, app: &App) {
        self.close_editor();
        let settings = self.settings.borrow_mut().take();
        if let Some(s) = settings {
            let (open, page) = (s.window().is_visible(), s.current());
            if open {
                self.show_settings(app, Some(page));
                self.settings.borrow().iter().for_each(|new| new.window().take_place_of(s.window()));
                s.window().close();
            }
        }
        let setup = self.setup.borrow_mut().take();
        if let Some(s) = setup
            && s.window().is_visible()
        {
            self.show_setup(app);
            self.setup.borrow().iter().for_each(|new| new.window().take_place_of(s.window()));
            s.window().close();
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

    pub fn show_traces(&self, app: &App) {
        let s = self.settings.borrow().clone();
        if let Some(s) = s {
            s.show_traces(app);
        }
    }

    /// Shows where auto scroll started.
    pub fn mark(&self, p: Option<Point>) {
        self.mark.borrow_mut().get_or_insert_with(Mark::new).show(p);
    }

    /// Draws every page into image files. For checking the interface during development.
    pub fn snapshots(&self, app: &App, folder: &std::path::Path) {
        let only = std::env::var("MOU_SNAPSHOT_LOOK").unwrap_or_default();
        for dark in [false, true] {
            if (only == "dark" && !dark) || (only == "light" && dark) {
                continue;
            }
            let look = if dark { "dark" } else { "light" };
            for page in settings::PAGES {
                self.show_settings(app, Some(page));
                let s = self.settings.borrow().clone();
                if let Some(s) = s {
                    s.window().snapshot(&folder.join(format!("{page}-{look}.png")), dark);
                    for u in s.window().unnamed() {
                        eprintln!("{page}: no name for VoiceOver: {u}");
                    }
                    if !dark {
                        s.window().scroll_to_end();
                        s.window().snapshot(&folder.join(format!("{page}-end.png")), dark);
                    }
                }
            }
            self.show_setup(app);
            if let Some(s) = &*self.setup.borrow() {
                s.window().snapshot(&folder.join(format!("setup-{look}.png")), dark);
                for u in s.window().unnamed() {
                    eprintln!("setup: no name for VoiceOver: {u}");
                }
            }
            self.show_settings(app, Some("buttons"));
            self.edit_mapping(app, &mapping::Edit::Existing(0));
            if let Some(e) = &*self.editor.borrow() {
                e.window().snapshot(&folder.join(format!("mapping-{look}.png")), dark);
                for u in e.window().unnamed() {
                    eprintln!("mapping: no name for VoiceOver: {u}");
                }
            }
            self.close_editor();
        }
    }
}
