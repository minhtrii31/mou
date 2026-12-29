//! A report about a problem. The user sees all of it before anything leaves the app, and sends it on their own.

use crate::app::App;
use mou_core::text::t;
use mou_core::types::DeviceKind;
use mou_sys::private::Feature;
use mou_sys::ui::{self, Answer, Facts};
use std::fmt::Write;

const FORM: &str = "https://github.com/minhtrii31/mou/issues/new?template=bug_report.yml";
/// GitHub refuses addresses that are much longer.
const LONGEST: usize = 6000;
const LINES: usize = 40;

struct Report {
    macos: String,
    mice: String,
    /// The newest line is the last one.
    log: Vec<String>,
}

impl Report {
    fn new(app: &App) -> Self {
        let mice = app.mice().into_iter().filter(|m| m.info.kind == DeviceKind::Mouse);
        let mice: Vec<String> = mice
            .map(|m| {
                let i = m.info;
                format!("{} ({:04x}:{:04x}, {})", i.name, i.vendor, i.product, i.transport)
            })
            .collect();
        let home = std::env::var("HOME").unwrap_or_default();
        let log = std::fs::read(app.store.borrow().paths().log()).unwrap_or_default();
        let mut log = last_lines(&String::from_utf8_lossy(&log), &home);
        let missing: Vec<&str> = Feature::missing().into_iter().map(Feature::title).collect();
        if !missing.is_empty() {
            log.push(format!("not available: {}", missing.join(", ")));
        }
        Self { macos: mou_sys::prefs::macos_build(), mice: mice.join("; "), log }
    }

    fn text(&self) -> String {
        let mice = if self.mice.is_empty() { "-" } else { &self.mice };
        let version = env!("CARGO_PKG_VERSION");
        format!("mou {version}\nmacOS {}\n{mice}\n\n{}\n", self.macos, self.log.join("\n"))
    }

    /// The form with everything filled in that mou knows. Old lines of the log go first if it gets too long.
    fn address(&self) -> String {
        let mut url = FORM.to_owned();
        for (field, value) in
            [("version", env!("CARGO_PKG_VERSION")), ("macos", &self.macos), ("mouse", &self.mice)]
        {
            let _ = write!(url, "&{field}={}", encoded(value));
        }
        url += "&log=";
        let mut log: Vec<String> = Vec::new();
        let mut room = LONGEST.saturating_sub(url.len());
        for line in self.log.iter().rev().map(|l| encoded(&format!("{l}\n"))) {
            let Some(rest) = room.checked_sub(line.len()) else { break };
            room = rest;
            log.push(line);
        }
        log.reverse();
        url + &log.concat()
    }
}

fn last_lines(log: &str, home: &str) -> Vec<String> {
    let lines: Vec<&str> = log.lines().collect();
    let last = &lines[lines.len().saturating_sub(LINES)..];
    // The folder of the user has their name.
    last.iter().map(|l| if home.is_empty() { (*l).to_owned() } else { l.replace(home, "~") }).collect()
}

fn encoded(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b.into());
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

pub fn open(app: &App) {
    let report = Report::new(app);
    let mice = if report.mice.is_empty() { "–" } else { &report.mice.replace("; ", "\n") };
    let answer = Facts {
        title: t("Report a Problem"),
        note: t("Opens a public form on GitHub. You send it yourself."),
        facts: &[("mou", env!("CARGO_PKG_VERSION")), ("macOS", &report.macos), (t("Mouse"), mice)],
        more: (t("Last lines of the log"), &report.log.join("\n")),
        buttons: [t("Open the Form"), t("Cancel"), t("Copy")],
    }
    .ask();
    match answer {
        Answer(0) => {
            ui::open_url(&report.address());
        }
        Answer(2) => ui::copy_text(&report.text()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_names_no_user_and_fits_into_an_address() {
        let log: String = (0..100).map(|i| format!("line {i} /home/somebody/x & y=ü\n")).collect();
        let log = last_lines(&log, "/home/somebody");
        assert_eq!((log.len(), log[0].as_str()), (LINES, "line 60 ~/x & y=ü"));

        let mut r = Report { macos: "27.3".into(), mice: "A & B (1:2)".into(), log };
        let url = r.address();
        assert!(url.contains(
            "&macos=27.3&mouse=A%20%26%20B%20%281%3A2%29&log=line%2060%20~%2Fx%20%26%20y%3D%C3%BC%0A"
        ));
        assert!(!url.contains("somebody") && r.text().contains("line 99"));

        r.log = (0..LINES).map(|i| format!("{i} {}", "ü".repeat(90))).collect();
        let url = r.address();
        assert!(
            url.len() <= LONGEST && url.contains("%0A39%20") && !url.contains("log=0%20"),
            "{}",
            url.len()
        );
    }
}
