//! Questions, file dialogs, and the clipboard.

use super::layout::{Align, card, column, line, padded, row, sections, spacer};
use super::menu::need_main_menu;
use super::{Button, Checkbox, Disclosure, Label, Style, TextArea, View, Window, app_icon, mtm, ns};
#[cfg(any(debug_assertions, feature = "update-test"))]
use objc2::Message;
use objc2::rc::Retained;
#[cfg(any(debug_assertions, feature = "update-test"))]
use objc2_app_kit::NSButton;
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSApplication, NSModalPanelWindowLevel,
    NSModalResponseOK, NSOpenPanel, NSPasteboard, NSPasteboardTypeString, NSSavePanel, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer(pub usize);

/// Asks a question on the window that is in front, and waits. Returns the index of the chosen button.
///
/// The first button is the one that Return presses, unless the question is critical: what cannot be taken back has to be
/// clicked. Among several buttons, the last one is what Escape and an interrupted question mean.
pub fn alert(
    title: &str,
    text: &str,
    buttons: &[&str],
    critical: bool,
    extra: Option<(&View, f64, f64)>,
) -> Answer {
    Answer::ask(title, text, buttons, critical, extra)
}

/// A new version, and what to do about it. An alert would put all of this into one narrow, tall column.
pub struct Offer<'a> {
    pub title: &'a str,
    pub note: &'a str,
    pub text: &'a str,
    pub check: &'a Checkbox,
    /// Yes, not now, and never. Escape and an interrupted question mean “not now”.
    pub buttons: [&'a str; 3],
}

const OFFER_WIDTH: f64 = 420.0;

impl Offer<'_> {
    /// Asks on the window that is in front, and waits.
    pub fn ask(&self) -> Answer {
        let [yes, later, never]: [Button; 3] = std::array::from_fn(|i| {
            Button::new(self.buttons[i], move || {
                NSApplication::sharedApplication(mtm())
                    .stopModalWithCode(NSAlertFirstButtonReturn + isize::try_from(i).unwrap_or(1));
            })
        });
        let (yes, later) = (yes.default(), later.cancel());
        let head = vec![
            Label::new(self.title, Style::Heading).unbroken().into(),
            Label::new(self.note, Style::Note).into(),
        ];
        let content = sections(
            14.0,
            vec![
                row(12.0, Align::Center, vec![app_icon(40.0), column(2.0, head), spacer()]),
                Label::new(self.text, Style::Body).into(),
                self.check.view(),
                row(8.0, Align::Center, vec![never.view(), spacer(), later.view(), yes.view()]),
            ],
        );
        let w = Window::new(self.title, (OFFER_WIDTH, 200.0), false);
        w.hide_title();
        w.set_content(&padded(content, 20.0, 20.0).width(OFFER_WIDTH));
        w.fit();
        #[cfg(feature = "update-test")]
        let _timer = test_answer(
            w.raw(),
            &[&yes, &later, &never].map(|b| b.raw().clone()),
            Some(self.check.raw()),
            format!("{}\n{}\n{}", self.title, self.note, self.text),
        );
        #[cfg(debug_assertions)]
        let _picture = picture(w.raw(), later.raw());
        Answer::from_response(run_window(w.raw()), 3, 1)
    }
}

/// Shows a few facts before something is done with them, and the rest of them only on request.
pub struct Facts<'a> {
    pub title: &'a str,
    pub note: &'a str,
    pub facts: &'a [(&'a str, &'a str)],
    /// A long text and its name.
    pub more: (&'a str, &'a str),
    /// Yes, no, and something else. Escape means “no”.
    pub buttons: [&'a str; 3],
}

const FACTS_WIDTH: f64 = 460.0;

impl Facts<'_> {
    /// Asks on the window that is in front, and waits.
    pub fn ask(&self) -> Answer {
        let [yes, no, other]: [Button; 3] = std::array::from_fn(|i| {
            Button::new(self.buttons[i], move || {
                NSApplication::sharedApplication(mtm())
                    .stopModalWithCode(NSAlertFirstButtonReturn + isize::try_from(i).unwrap_or(1));
            })
        });
        let (yes, no) = (yes.default(), no.cancel());
        let w = Window::new(self.title, (FACTS_WIDTH, 200.0), false);
        let area = TextArea::new(self.more.0);
        area.set(self.more.1);
        let text = area.view().height(150.0);
        text.set_hidden(true);
        let toggle = {
            let text = text.clone();
            Disclosure::new(self.more.0, move |open| {
                text.set_hidden(!open);
                if let Some(w) = text.0.window()
                    && let Some(v) = w.contentView()
                {
                    super::window::fit(&w, v.fittingSize());
                }
            })
        };
        let mut rows: Vec<View> = self
            .facts
            .iter()
            .map(|(name, value)| line(name, "", Some(Label::new(value, Style::Note).selectable().into())))
            .collect();
        rows.push(line(self.more.0, "", Some(toggle.view())));
        rows.push(text);
        let head = vec![
            Label::new(self.title, Style::Heading).unbroken().into(),
            Label::new(self.note, Style::Note).into(),
        ];
        let content = sections(
            16.0,
            vec![
                row(12.0, Align::Center, vec![app_icon(40.0), column(2.0, head), spacer()]),
                card(rows),
                row(8.0, Align::Center, vec![other.view(), spacer(), no.view(), yes.view()]),
            ],
        );
        w.hide_title();
        w.set_content(&padded(content, 20.0, 20.0).width(FACTS_WIDTH));
        w.fit();
        #[cfg(debug_assertions)]
        let _picture = (toggle.clone().click_for_picture(), picture(w.raw(), no.raw()));
        Answer::from_response(run_window(w.raw()), 3, 1)
    }
}

/// Shows a window as a sheet of the one in front, or alone and above the others if there is none.
fn run_window(w: &NSWindow) -> isize {
    need_main_menu();
    let app = NSApplication::sharedApplication(mtm());
    app.activate();
    let parent = front(&app);
    if let Some(p) = &parent {
        p.beginSheet_completionHandler(w, None);
    } else {
        // It is a question, so there is nothing to close or to put into the Dock.
        w.setStyleMask(NSWindowStyleMask::Titled | NSWindowStyleMask::FullSizeContentView);
        w.setLevel(NSModalPanelWindowLevel);
        w.center();
    }
    let response = app.runModalForWindow(w);
    if let Some(p) = &parent {
        p.endSheet(w);
    }
    w.orderOut(None);
    response
}

impl Answer {
    fn ask(
        title: &str,
        text: &str,
        buttons: &[&str],
        critical: bool,
        extra: Option<(&View, f64, f64)>,
    ) -> Self {
        let a = NSAlert::new(mtm());
        a.setMessageText(&ns(title));
        a.setInformativeText(&ns(text));
        if critical {
            a.setAlertStyle(NSAlertStyle::Critical);
        }
        let safe = (buttons.len() > 1).then(|| buttons.len() - 1);
        for (i, b) in buttons.iter().enumerate() {
            let button = a.addButtonWithTitle(&ns(b));
            if safe == Some(i) {
                button.setKeyEquivalent(&ns("\u{1b}"));
            } else if i == 0 && critical && buttons.len() > 1 {
                button.setHasDestructiveAction(true);
                button.setKeyEquivalent(&ns(""));
            }
        }
        if let Some((v, w, h)) = extra {
            v.0.setTranslatesAutoresizingMaskIntoConstraints(true);
            v.0.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h)));
            a.setAccessoryView(Some(&v.0));
        }
        need_main_menu();
        NSApplication::sharedApplication(mtm()).activate();
        #[cfg(feature = "update-test")]
        let _timer = {
            let message = format!("{}\n{}", a.messageText(), a.informativeText());
            // SAFETY: the window of an alert exists as long as the alert.
            test_answer(&a.window(), &a.buttons().to_vec(), None, message)
        };
        #[cfg(debug_assertions)]
        // SAFETY: as above.
        let _picture = a.buttons().lastObject().and_then(|b| picture(&a.window(), &b));
        Self::from_response(run(&a), buttons.len(), safe.unwrap_or(0))
    }

    fn from_response(response: isize, count: usize, fallback: usize) -> Self {
        let choice = response.checked_sub(NSAlertFirstButtonReturn).and_then(|r| usize::try_from(r).ok());
        Self(choice.filter(|&i| i < count).unwrap_or(fallback))
    }
}

/// Shows the question as a sheet of the window it belongs to, or alone if there is none.
fn run(a: &NSAlert) -> isize {
    let app = NSApplication::sharedApplication(mtm());
    let Some(w) = front(&app) else { return a.runModal() };
    let done = block2::RcBlock::new(|response: isize| {
        NSApplication::sharedApplication(mtm()).stopModalWithCode(response);
    });
    a.beginSheetModalForWindow_completionHandler(&w, Some(&done));
    // SAFETY: the window of an alert exists as long as the alert.
    app.runModalForWindow(&a.window())
}

/// The window that the user is working in, or the last sheet on it.
fn front(app: &NSApplication) -> Option<Retained<NSWindow>> {
    let usable = |w: &Retained<NSWindow>| {
        w.isVisible() && !w.isMiniaturized() && w.styleMask().contains(NSWindowStyleMask::Titled)
    };
    let mut w = app.keyWindow().or_else(|| app.mainWindow()).filter(usable)?;
    while let Some(sheet) = w.attachedSheet() {
        w = sheet;
    }
    Some(w)
}

/// Takes a picture of the question and cancels it, for checking the interface during development.
#[cfg(debug_assertions)]
fn picture(w: &NSWindow, cancel: &NSButton) -> Option<crate::runloop::Timer> {
    let file = PathBuf::from(std::env::var_os("MOU_SNAPSHOTS")?).join(PICTURE.take()?);
    let (w, cancel) = (w.retain(), cancel.retain());
    if file.to_string_lossy().ends_with("dark.png") {
        // SAFETY: reads a constant of the framework.
        let dark =
            objc2_app_kit::NSAppearance::appearanceNamed(unsafe { objc2_app_kit::NSAppearanceNameDarkAqua });
        objc2_app_kit::NSAppearanceCustomization::setAppearance(&*w, dark.as_deref());
    }
    let timer = crate::runloop::Timer::new(move || {
        super::window::snapshot(&w, &file);
        // SAFETY: a button accepts a click without a sender.
        unsafe { cancel.performClick(None) };
    });
    timer.set(Some(crate::time::now() + 900 * mou_core::types::MS));
    Some(timer)
}

#[cfg(debug_assertions)]
impl Disclosure {
    /// Opens it before the picture, if the name of the file asks for that.
    fn click_for_picture(self) -> Option<crate::runloop::Timer> {
        PICTURE.with_borrow(|p| p.as_ref().is_some_and(|p| p.contains("-open-"))).then_some(())?;
        let timer = crate::runloop::Timer::new(move || {
            // SAFETY: a button accepts a click without a sender.
            unsafe { self.raw().performClick(None) };
        });
        timer.set(Some(crate::time::now() + 300 * mou_core::types::MS));
        Some(timer)
    }
}

#[cfg(debug_assertions)]
thread_local! {
    static PICTURE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The next question is only drawn into this file of the folder for snapshots, and then canceled.
#[cfg(debug_assertions)]
pub fn picture_next(file: &str) {
    PICTURE.set(Some(file.into()));
}

/// Exercise the real controls in the modal run loop of the isolated test app.
#[cfg(feature = "update-test")]
fn test_answer(
    w: &NSWindow,
    buttons: &[Retained<NSButton>],
    check: Option<&NSButton>,
    message: String,
) -> Option<crate::runloop::Timer> {
    let home = PathBuf::from(std::env::var_os("MOU_HOME")?);
    if !home.is_absolute() {
        return None;
    }
    let requested = std::env::var("MOU_TEST_ALERT").ok()?.parse::<usize>().ok()?;
    // Only the update offer and informational messages, never other questions such as uninstall.
    let index = if check.is_some() { requested } else { 0 };
    if check.is_none() && buttons.len() != 1 {
        return None;
    }
    let (w, button, check) = (w.retain(), buttons.get(index)?.clone(), check.map(Message::retain));
    let timer = crate::runloop::Timer::new(move || {
        if let Some(check) = &check {
            if std::env::var("MOU_TEST_TOGGLE").as_deref() == Ok("1") {
                // SAFETY: a checkbox accepts a click without a sender.
                unsafe { check.performClick(None) };
            }
            super::window::snapshot(&w, &home.join("offer.png"));
        }
        let _ = std::fs::write(home.join("alert.txt"), &message);
        // SAFETY: a button accepts a click without a sender.
        unsafe { button.performClick(None) };
    });
    timer.set(Some(crate::time::now() + 500 * mou_core::types::MS));
    Some(timer)
}

/// Lets the user choose an existing file.
pub fn choose_file(message: &str, start: Option<&std::path::Path>) -> Option<PathBuf> {
    choose(message, start, false)
}

/// Lets the user choose an app, a file, or a folder.
pub fn choose_any(message: &str, start: Option<&std::path::Path>) -> Option<PathBuf> {
    choose(message, start, true)
}

fn choose(message: &str, start: Option<&std::path::Path>, folders: bool) -> Option<PathBuf> {
    let p = NSOpenPanel::openPanel(mtm());
    p.setMessage(Some(&ns(message)));
    p.setCanChooseDirectories(folders);
    p.setAllowsMultipleSelection(false);
    if let Some(s) = start {
        p.setDirectoryURL(Some(&objc2_foundation::NSURL::fileURLWithPath(&ns(&s.to_string_lossy()))));
    }
    need_main_menu();
    NSApplication::sharedApplication(mtm()).activate();
    if p.runModal() != NSModalResponseOK {
        return None;
    }
    Some(PathBuf::from(p.URL()?.path()?.to_string()))
}

/// Lets the user choose where to save something.
pub fn choose_save(message: &str, name: &str) -> Option<PathBuf> {
    let p = NSSavePanel::savePanel(mtm());
    p.setMessage(Some(&ns(message)));
    p.setNameFieldStringValue(&ns(name));
    need_main_menu();
    NSApplication::sharedApplication(mtm()).activate();
    if p.runModal() != NSModalResponseOK {
        return None;
    }
    Some(PathBuf::from(p.URL()?.path()?.to_string()))
}

pub fn copy_text(t: &str) {
    let p = NSPasteboard::generalPasteboard();
    p.clearContents();
    // SAFETY: reads a constant of the framework.
    p.setString_forType(&ns(t), unsafe { NSPasteboardTypeString });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dismissing_a_question_never_implies_consent() {
        let answer = |response| Answer::from_response(response, 3, 1);
        assert_eq!(answer(NSAlertFirstButtonReturn), Answer(0));
        assert_eq!(answer(NSAlertFirstButtonReturn + 1), Answer(1));
        assert_eq!(answer(NSAlertFirstButtonReturn + 2), Answer(2));
        for other in [-1_001, 0, NSAlertFirstButtonReturn + 3] {
            assert_eq!(answer(other), Answer(1));
        }
    }
}
