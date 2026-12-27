//! What mou does right now: events with their device, rules, and result.

use crate::app::{App, act, with};
use crate::ui::bind::{Builder, rule_title};
use crate::ui::settings::{Live, Page};
use mou_core::text::{number, sentence, t};
use mou_core::tf;
use mou_sys::ui::{
    Align, Button, Label, Style, Switch, TextArea, card, copy_text, equal_row, padded, row, section,
    sections, spacer, wide,
};
use std::cell::Cell;

/// Values that change all the time.
#[derive(Clone)]
pub struct Numbers {
    typical: Label,
    slowest: Label,
    memory: Label,
    cpu: Label,
    note: Label,
}

pub fn page() -> (Page, Live) {
    let b = Builder::default();
    let context = |title| {
        let l = Label::new("", Style::Body).selectable();
        let name = Label::new(title, Style::Body);
        (wide(row(16.0, Align::Center, vec![name.view(), spacer(), l.view()])), l)
    };
    let (app_row, app) = context(t("App in front"));
    let (profile_row, profile) = context(t("Profile"));
    let problem = Label::new("", Style::Warning).selectable();
    let problem_row = wide(problem.view());
    let hidden = problem_row.clone();
    b.on_update(move |cx| {
        app.set(&cx.app.front_app().map_or_else(
            || sentence(t("unknown")),
            |f| if f.bundle_id.is_empty() { f.name } else { format!("{} ({})", f.name, f.bundle_id) },
        ));
        profile.set(&cx.app.profile().map_or_else(|| sentence(t("profile|none")), |p| p.to_string()));
        let last = cx.app.problems.borrow().back().cloned();
        hidden.set_hidden(last.is_none());
        problem.set(&tf!("Last problem: {}", last.unwrap_or_default()));
    });

    let list = TextArea::new(t("Events, newest at the bottom"));
    let pause = Switch::new(t("Stop the list"), |on| {
        with(|a| a.interface.pause_traces(on));
    });
    let foot = row(
        8.0,
        Align::Center,
        vec![
            pause.view(),
            Label::new(t("Stop the list"), Style::Note).view(),
            spacer(),
            Button::new(t("Clear"), || {
                with(|a| {
                    a.traces.borrow_mut().clear();
                    a.refresh();
                });
            })
            .into(),
            Button::new(t("Copy"), || act(|a| copy_text(&text(a)))).into(),
        ],
    );

    let value = || Label::new("–", Style::Title);
    let numbers = Numbers {
        typical: value(),
        slowest: value(),
        memory: value(),
        cpu: value(),
        note: Label::new("", Style::Note),
    };
    let figure = |l: &Label, name| sections(1.0, vec![l.view(), Label::new(name, Style::Note).view()]);
    let figures = equal_row(
        12.0,
        vec![
            figure(&numbers.typical, t("Half of all events")),
            figure(&numbers.slowest, t("99% of all events")),
            figure(&numbers.memory, t("Memory")),
            figure(&numbers.cpu, t("CPU")),
        ],
    );
    let view = sections(
        26.0,
        vec![
            section(
                t("Live"),
                t(
                    "Click and scroll to see which rules apply and what mou makes of each event. The list exists only in memory and only while this page is open.",
                ),
                card(vec![padded(list.view().height(270.0), 6.0, 6.0), padded(foot, 14.0, 10.0)]),
            ),
            section(t("Speed of mou"), "", card(vec![wide(figures), wide(numbers.note.view())])),
            section(t("Right now"), "", card(vec![app_row, profile_row, problem_row])),
        ],
    );
    (Page { view, updates: b.finish() }, Live { list, numbers, paused: Cell::new(false) })
}

/// The list of events.
pub fn text(a: &App) -> String {
    let config = a.config();
    let mice = a.mice();
    let traces = a.traces.borrow();
    let start = traces.front().map_or(0, |t| t.t);
    if traces.is_empty() {
        return t("Waiting for the mouse…").into();
    }
    let lines = traces.iter().map(|e| {
        let device = e
            .device
            .and_then(|d| mice.iter().find(|m| m.id == d))
            .map_or(t("unknown device"), |m| m.info.name.as_str())
            .to_string();
        let rules: Vec<String> =
            e.rules.iter().filter_map(|i| config.rules.get(*i).map(|r| rule_title(*i, r))).collect();
        let rules = if rules.is_empty() { t("no rule").into() } else { rules.join(" + ") };
        let seconds = number((e.t - start) as f64 / 1e9, 3);
        format!("{seconds:>8} s  {device}\n            {}\n            → {}  [{rules}]", e.input, e.output)
    });
    lines.collect::<Vec<_>>().join("\n")
}

impl Numbers {
    pub fn set(&self, a: &App, memory: u64, cpu: Option<f64>) {
        let l = a.events.latency().unwrap_or_default();
        if l.count > 0 {
            self.typical.set(&tf!("< {} µs", l.p50));
            self.slowest.set(&tf!("< {} µs", l.p99));
            self.note.set(&tf!(
                "Measured over {} events; the longest took {} µs. macOS had to restart the event tap {} times.",
                l.count,
                number(l.max, 0),
                l.interruptions
            ));
        } else {
            self.note.set(t("The time mou adds to an event. No event has been measured yet."));
        }
        self.memory.set(&tf!("{} MB", number(memory as f64 / 1_048_576.0, 1)));
        if let Some(c) = cpu {
            self.cpu.set(&tf!("{} %", number(c, 1)));
        }
    }
}
