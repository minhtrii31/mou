//! What mou does right now: events with their device, rules, and result.

use crate::app::{App, Mouse, act, with};
use crate::threads::latency::Summary;
use crate::ui::action::button_title;
use crate::ui::bind::{Builder, rule_title};
use crate::ui::window::{Live, Page};
use mou_core::config::Config;
use mou_core::engine::Trace;
use mou_core::text::{number, sentence, t};
use mou_core::tf;
use mou_core::types::DeviceId;
use mou_sys::ui::{
    Button, Label, List, Row, Sign, Style, card, centered, copy_text, equal_row, line, section, section_with,
    sections, warning, wide,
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
        let l = Label::new("", Style::Body).subdued().selectable().single_line();
        (line(title, "", Some(l.view())), l)
    };
    let (app_row, app) = context(t("App in front"));
    let (profile_row, profile) = context(t("Profile"));
    let problem = Label::new("", Style::Body).selectable();
    let problem_row = wide(warning(&problem));
    let (hidden, without) = (problem_row.clone(), profile_row.clone());
    b.on_update(move |cx| {
        app.set(&cx.app.front_app().map_or_else(
            || sentence(t("unknown")),
            |f| if f.bundle_id.is_empty() { f.name } else { format!("{} ({})", f.name, f.bundle_id) },
        ));
        // Most people have none.
        without.set_hidden(cx.config.profiles.is_empty());
        profile.set(&cx.app.profile().map_or_else(|| sentence(t("profile|none")), |p| p.to_string()));
        let last = cx.app.problems.borrow().back().cloned();
        hidden.set_hidden(last.is_none());
        problem.set(&tf!("Last problem: {}", last.unwrap_or_default()));
    });

    let list = List::new(t("Events, newest first"), true, 5, |_| {}).steady();
    let stop = Button::symbol("pause", t("Stop the list"), || act(|a| a.interface.pause_traces(true)));
    let go_on = Button::symbol("play", t("Continue the list"), || act(|a| a.interface.pause_traces(false)));
    go_on.view().set_hidden(true);
    let clear = Button::symbol("trash", t("Clear the list"), || {
        with(|a| {
            a.traces.borrow_mut().clear();
            a.refresh();
        });
    });
    let copy = Button::symbol("doc.on.doc", t("Copy the list"), || act(|a| copy_text(&text(a))));
    let tools = vec![stop.view(), go_on.view(), copy.view(), clear.view()];

    let value = || Label::new("–", Style::Title).centered().selectable().single_line();
    let numbers = Numbers {
        typical: value(),
        slowest: value(),
        memory: value(),
        cpu: value(),
        note: Label::new("", Style::Note),
    };
    let figure = |l: &Label, name| {
        centered(2.0, vec![l.view(), Label::new(name, Style::Note).centered().single_line().view()])
    };
    let figures = equal_row(
        8.0,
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
            section_with(
                t("Live"),
                t("The list exists only in memory and only while this page is open."),
                tools,
                card(vec![list.view()]),
            ),
            section(t("Right now"), "", card(vec![app_row, profile_row, problem_row])),
            section(t("Delay and load"), "", card(vec![wide(figures), wide(numbers.note.view())])),
        ],
    );
    let live = Live { list, numbers, paused: Cell::new(false), stop: stop.view(), go_on: go_on.view() };
    (Page { view, updates: b.finish() }, live)
}

/// What an event is without its numbers, so that one turn of the wheel is one row and not fifty.
fn shape(e: &Trace) -> (String, Option<DeviceId>, &[usize]) {
    let text = e.input.chars().filter(|c| !c.is_numeric() && !matches!(c, '.' | ',')).collect();
    (text, e.device, &e.rules)
}

/// The events for the list, newest first. Events of the same kind right after each other share a row, which
/// shows the newest of them.
pub fn rows(a: &App) -> Vec<Row> {
    const MOST: usize = 60;
    let (config, mice, traces) = (a.config(), a.mice(), a.traces.borrow());
    let mut groups: Vec<(&Trace, usize)> = Vec::new();
    for e in traces.iter().rev() {
        let full = groups.len() == MOST;
        match groups.last_mut() {
            Some((newest, count)) if shape(newest) == shape(e) => *count += 1,
            _ if full => break,
            _ => groups.push((e, 1)),
        }
    }
    if groups.is_empty() {
        return vec![Row {
            symbol: "computermouse",
            sign: Sign::State,
            title: t("Click, or turn the wheel").into(),
            note: t("Here you see what mou makes of it, and which rules apply.").into(),
            ..Default::default()
        }];
    }
    let row = |(e, count): (&Trace, usize)| {
        let wheel = [t("trace|wheel"), t("trace|scroll gesture")].iter().any(|w| e.input.contains(w));
        let (device, rules) = who(e, &mice, &config);
        Row {
            symbol: if wheel { "arrow.up.and.down.circle" } else { "computermouse" },
            title: title(&e.input),
            note: format!("→ {}  ·  {rules}", e.output),
            extra: if count > 1 { format!("× {count}") } else { String::new() },
            full: format!("{device}\n{}\n→ {}\n{rules}", sentence(&e.input), e.output),
            ..Default::default()
        }
    };
    groups.into_iter().map(row).collect()
}

/// What came from the mouse, with the names of the buttons that the pages use and not those of the file.
fn title(input: &str) -> String {
    let plain = (0..5).map(mou_core::types::Button).find_map(|b| {
        let (down, up) = (tf!("{} down", b), tf!("{} up", b));
        let known = [down, up].into_iter().find(|text| input.contains(text.as_str()))?;
        Some(input.replace(&known, &known.replace(&b.to_string(), &button_title(b).to_lowercase())))
    });
    sentence(plain.as_deref().unwrap_or(input))
}

/// The names of the device and of the rules.
fn who(e: &Trace, mice: &[Mouse], config: &Config) -> (String, String) {
    let device = mice.iter().find(|m| Some(m.id) == e.device);
    let device = device.map_or(t("unknown device"), |m| m.info.name.as_str()).to_string();
    let rules: Vec<String> =
        e.rules.iter().filter_map(|i| config.rules.get(*i).map(|r| rule_title(*i, r))).collect();
    (device, if rules.is_empty() { t("no rule").into() } else { rules.join(" + ") })
}

/// All events as text, to pass on.
fn text(a: &App) -> String {
    let config = a.config();
    let mice = a.mice();
    let traces = a.traces.borrow();
    let start = traces.front().map_or(0, |t| t.t);
    if traces.is_empty() {
        return t("Waiting for the mouse…").into();
    }
    let lines = traces.iter().map(|e| {
        let (device, rules) = who(e, &mice, &config);
        let seconds = number((e.t - start) as f64 / 1e9, 3);
        format!("{seconds:>8} s  {device}\n            {}\n            → {}  [{rules}]", e.input, e.output)
    });
    lines.collect::<Vec<_>>().join("\n")
}

impl Numbers {
    pub fn set(&self, memory: u64, cpu: Option<f64>) {
        self.memory.set(&tf!("{} MB", number(memory as f64 / 1_048_576.0, 1)));
        if let Some(c) = cpu {
            self.cpu.set(&tf!("{} %", number(c, 1)));
        }
    }

    /// The event thread answers a moment after it was asked, so that the interface never waits for it.
    pub fn set_latency(&self, l: &Summary) {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_turn_of_the_wheel_has_one_shape() {
        let of = |input: &str| Trace {
            t: 0,
            device: None,
            input: input.into(),
            rules: vec![0],
            output: String::new(),
        };
        let (a, b) = (of("wheel vertical +1 notches, +1.5 lines"), of("wheel vertical +2 notches, +3 lines"));
        assert_eq!(shape(&a), shape(&b));
        assert_ne!(shape(&a), shape(&of("wheel vertical -1 notches, -1.5 lines")));
        assert_ne!(shape(&a), shape(&Trace { rules: vec![1], ..a.clone() }));
    }
}
