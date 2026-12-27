//! Says what is wrong and offers the way out, above a page.

use crate::app::{App, Status, act};
use crate::ui::{prefs, setup, undo};
use mou_core::text::t;
use mou_core::tf;
use mou_sys::ui::{Align, Button, Ink, Label, Style, Symbol, View, card, padded, row, sections};

pub struct Banner {
    view: View,
    title: Label,
    text: Label,
    button: Button,
    /// Goes back to the last valid version of the file.
    undo: Button,
}

/// The title, an explanation, and the button that helps.
type News = (String, String, &'static str);

impl Banner {
    pub fn new() -> Self {
        let title = Label::new("", Style::Heading);
        let text = Label::new("", Style::Note);
        let button = Button::new("", || act(clicked));
        let undo = Button::new(t("Undo the Mistake"), || act(undo::undo));
        let symbol = Symbol::new("exclamationmark.triangle", 20.0);
        symbol.tint(Ink::Warning);
        let content = row(
            12.0,
            Align::Center,
            vec![
                symbol.view(),
                // Takes the room that is left, so that the text gets as few lines as possible.
                sections(2.0, vec![title.view(), text.view()]),
                row(8.0, Align::Center, vec![undo.view(), button.view()]),
            ],
        );
        Self { view: card(vec![padded(content, 14.0, 11.0)]), title, text, button, undo }
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// Returns whether there is something to say.
    pub fn update(&self, app: &App) -> bool {
        let mistake = mistake(app);
        // Without an earlier version there is nothing to go back to.
        self.undo.view().set_hidden(mistake.is_none() || !undo::can_undo(app));
        self.show(mistake.or_else(|| state(app)))
    }

    /// Only what matters for the settings of mou itself.
    pub fn update_mistake(&self, app: &App) -> bool {
        self.show(mistake(app))
    }

    fn show(&self, news: Option<News>) -> bool {
        let Some((title, text, button)) = news else { return false };
        self.title.set(&title);
        self.text.set(&text);
        self.button.set_title(button);
        true
    }
}

fn mistake(app: &App) -> Option<News> {
    let e = app.store.borrow().error().cloned()?;
    let rest = t("Until it is fixed, mou uses the last valid settings.");
    Some((
        tf!("config.toml has a mistake in line {}", e.line),
        format!("{}\n{rest}", e.message),
        t("Open File"),
    ))
}

fn state(app: &App) -> Option<News> {
    let (text, button) = match app.status() {
        Status::Active => {
            let name = app.other_app()?;
            let text = t(
                "Both change the same mouse, and what they do adds up: reversed twice is not reversed. It is best to use only one.",
            );
            return Some((tf!("{} is running too", name), text.into(), t("Keep Both")));
        }
        Status::Starting | Status::Paused => return None,
        Status::NoPermission => (t("Without it, mou cannot change anything."), t("Set Up…")),
        Status::NeedsRestart => (t("macOS asks for this once."), t("Set Up…")),
        Status::PausedAfterCrashes => (t("Your mouse works as without mou."), t("Resume")),
        // What went wrong is still in memory, so going on would end the same way.
        Status::Broken => (t("Your mouse works as without mou."), t("Restart mou")),
    };
    Some((app.status().text().into(), text.into(), button))
}

fn clicked(a: &App) {
    if a.store.borrow().error().is_some() {
        let file = a.store.borrow().paths().config();
        return prefs::open_file(&file);
    }
    match a.status() {
        Status::NoPermission | Status::NeedsRestart => a.interface.show_setup(a, true),
        Status::Active => a.accept_other_app(),
        Status::Broken => setup::restart(),
        _ => a.set_paused(false),
    }
}
