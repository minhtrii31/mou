//! Finds the window under the pointer and gives it the focus if wanted. Asking the window server is usually
//! fast but not always, which is why the event thread does not do it.

use super::events::{self, Events};
use mou_core::types::{AppInfo, Ns, Point};
use mou_sys::window::{self, Window};
use mou_sys::{app, post, time};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Focus {
    pub delay: Ns,
    pub raise: bool,
}

pub enum Message {
    /// `focus` is set if a device moved the pointer whose rules want the focus to follow.
    Pointer {
        at: Point,
        focus: Option<Focus>,
    },
    /// Apps started or quit, so process numbers may be stale.
    AppsChanged,
    Events(Events),
    Stop,
}

pub fn start() -> Sender<Message> {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("mou.hover".into())
        .spawn(move || run(&rx))
        .expect("the hover thread can start");
    tx
}

/// Waits until the pointer has rested on one window long enough.
#[derive(Debug, Default)]
struct Rest {
    window: Option<Window>,
    since: Ns,
    focus: Option<Focus>,
    done: bool,
}

impl Rest {
    fn update(&mut self, t: Ns, w: Option<Window>, focus: Option<Focus>) {
        if w != self.window {
            *self = Self { window: w, since: t, focus, done: false };
        }
        self.focus = focus.or(self.focus);
    }

    fn due(&self) -> Option<Ns> {
        let f = self.focus.filter(|_| !self.done && self.window.is_some())?;
        Some(self.since + f.delay)
    }
}

fn run(rx: &Receiver<Message>) {
    let mut events: Option<Events> = None;
    let mut apps: HashMap<i32, Option<Arc<AppInfo>>> = HashMap::new();
    // What the event thread knows. Nothing yet: the first look can come before there is a way to tell it.
    let mut told: Option<Option<Arc<AppInfo>>> = None;
    let mut rest = Rest::default();
    loop {
        let wait = rest.due().map(|d| Duration::from_nanos(d.saturating_sub(time::now())));
        let first = match wait {
            Some(w) => rx.recv_timeout(w),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let mut look = None;
        match first {
            Err(RecvTimeoutError::Timeout) => {
                rest.done = true;
                if let (Some(w), Some(f)) = (rest.window, rest.focus) {
                    follow(w, f);
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Ok(m) => {
                // Only the newest position matters.
                for m in std::iter::once(m).chain(rx.try_iter()) {
                    match m {
                        Message::Pointer { at, focus } => look = Some((at, focus)),
                        Message::AppsChanged => apps.clear(),
                        Message::Events(e) => events = Some(e),
                        Message::Stop => return,
                    }
                }
            }
        }
        let Some((at, focus)) = look else { continue };
        let w = window::at(at);
        rest.update(time::now(), w, focus);
        let app = w.and_then(|w| apps.entry(w.pid).or_insert_with(|| app::info(w.pid).map(Arc::new)).clone());
        if told.as_ref() != Some(&app)
            && let Some(e) = &events
        {
            told = Some(app.clone());
            e.send(events::Message::App(app));
        }
    }
}

/// Gives a window the focus, unless that would disturb something.
fn follow(w: Window, f: Focus) {
    if post::any_button_down() || !post::current_mods().is_empty() {
        return;
    }
    let front = app::frontmost().map(|(pid, _)| pid);
    let previous = front.and_then(window::focused);
    if previous.map(|p| p.id) == Some(w.id) || !window::is_ordinary(w) || window::is_menu_open() {
        return;
    }
    if window::focus(w, previous) && f.raise {
        window::raise(w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mou_core::types::MS;

    #[test]
    fn the_focus_waits_until_the_pointer_rests() {
        let f = Some(Focus { delay: 100 * MS, raise: false });
        let (a, b) = (Window { id: 1, pid: 1 }, Window { id: 2, pid: 1 });
        let mut r = Rest::default();
        r.update(10 * MS, Some(a), f);
        assert_eq!(r.due(), Some(110 * MS));
        // Moving inside of the same window does not start again.
        r.update(50 * MS, Some(a), f);
        assert_eq!(r.due(), Some(110 * MS));
        r.update(60 * MS, Some(b), f);
        assert_eq!(r.due(), Some(160 * MS));
        r.done = true;
        assert_eq!(r.due(), None);
        r.update(70 * MS, Some(b), f);
        assert_eq!(r.due(), None);
        r.update(80 * MS, None, f);
        assert_eq!(r.due(), None);
        // A trackpad moves the pointer: nothing follows.
        r.update(90 * MS, Some(a), None);
        assert_eq!(r.due(), None);
    }
}
