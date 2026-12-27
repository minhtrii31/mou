//! Questions, file dialogs, and the clipboard.

use super::{View, mtm, ns};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSApplication, NSModalResponseOK, NSOpenPanel,
    NSPasteboard, NSPasteboardTypeString, NSSavePanel,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer(pub usize);

/// Asks a question and waits. The first button is the default. Returns the index of the chosen button.
pub fn alert(
    title: &str,
    text: &str,
    buttons: &[&str],
    critical: bool,
    extra: Option<(&View, f64, f64)>,
) -> Answer {
    Answer::ask(title, text, buttons, critical, extra, None)
}

impl Answer {
    /// With a cancel button, Escape and interrupted dialogs choose it even when its title is custom.
    pub fn ask(
        title: &str,
        text: &str,
        buttons: &[&str],
        critical: bool,
        extra: Option<(&View, f64, f64)>,
        cancel: Option<usize>,
    ) -> Self {
        let a = NSAlert::new(mtm());
        a.setMessageText(&ns(title));
        a.setInformativeText(&ns(text));
        if critical {
            a.setAlertStyle(NSAlertStyle::Critical);
        }
        for (i, b) in buttons.iter().enumerate() {
            let button = a.addButtonWithTitle(&ns(b));
            if cancel == Some(i) {
                button.setKeyEquivalent(&ns("\u{1b}"));
            }
        }
        if let Some((v, w, h)) = extra {
            v.0.setTranslatesAutoresizingMaskIntoConstraints(true);
            v.0.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h)));
            a.setAccessoryView(Some(&v.0));
        }
        NSApplication::sharedApplication(mtm()).activate();
        #[cfg(feature = "update-test")]
        let _timer = test_answer(&a, cancel);
        Self::from_response(a.runModal(), buttons.len(), cancel.unwrap_or(0))
    }

    fn from_response(response: isize, count: usize, fallback: usize) -> Self {
        let choice = response.checked_sub(NSAlertFirstButtonReturn).and_then(|r| usize::try_from(r).ok());
        Self(choice.filter(|&i| i < count).unwrap_or(fallback))
    }
}

/// Exercise the real controls in the modal run loop of the isolated test app.
#[cfg(feature = "update-test")]
fn test_answer(a: &objc2::rc::Retained<NSAlert>, cancel: Option<usize>) -> Option<crate::runloop::Timer> {
    use objc2_app_kit::NSButton;
    let home = PathBuf::from(std::env::var_os("MOU_HOME")?);
    if !home.is_absolute() {
        return None;
    }
    let requested = std::env::var("MOU_TEST_ALERT").ok()?.parse::<usize>().ok()?;
    let check = a.accessoryView().and_then(|v| v.downcast::<NSButton>().ok());
    // Only the update offer and informational messages, never other questions such as uninstall.
    let index = match a.buttons().count() {
        3 if cancel == Some(1) && check.is_some() && requested < 3 => requested,
        1 => 0,
        _ => return None,
    };
    let a = a.clone();
    let timer = crate::runloop::Timer::new(move || {
        if let Some(check) = &check {
            if std::env::var("MOU_TEST_TOGGLE").as_deref() == Ok("1") {
                // SAFETY: a checkbox accepts a click without a sender.
                unsafe { check.performClick(None) };
            }
            super::window::snapshot(&a.window(), &home.join("offer.png"));
        }
        let message = format!("{}\n{}", a.messageText(), a.informativeText());
        let _ = std::fs::write(home.join("alert.txt"), message);
        // SAFETY: the index was checked above and an alert button accepts a click without a sender.
        unsafe { a.buttons().objectAtIndex(index).performClick(None) };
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
