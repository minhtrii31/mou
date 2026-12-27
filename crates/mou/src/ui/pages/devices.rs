//! Connected devices: what they are, what they can do, and settings stored inside of them.

use crate::app::{App, Mouse, speed_of, with};
use crate::ui::art;
use crate::ui::bind::Builder;
use crate::ui::settings::Page;
use mou_core::hidpp::{Battery, Charging};
use mou_core::text::{number, t};
use mou_core::tf;
use mou_core::types::{DeviceId, DeviceInfo, DeviceKind};
use mou_store::journal::Identity;
use mou_sys::ui::{
    Align, Button, Label, List, Row, Slider, Style, Switch, View, card, line, row, section, sections, spacer,
    wide,
};
use std::cell::Cell;
use std::rc::Rc;

fn battery(b: Option<Battery>) -> String {
    b.map_or_else(String::new, |b| match b.charging {
        Charging::Charging => tf!("{} %, charging", b.percent),
        Charging::Full => tf!("{} %, full", b.percent),
        Charging::Error => tf!("{} %, charging problem", b.percent),
        Charging::Discharging => tf!("{} %", b.percent),
    })
}

fn kind_title(d: &DeviceInfo) -> &'static str {
    if d.kind == DeviceKind::Mouse { t("device|Mouse") } else { t("device|Trackpad") }
}

fn connection(d: &DeviceInfo) -> &str {
    if d.transport.is_empty() { t("unknown connection") } else { &d.transport }
}

fn facts(a: &App, m: &Mouse) -> String {
    let d = &m.info;
    let mut out = vec![format!("{:04x}:{:04x}", d.vendor, d.product)];
    if let Some(n) = d.buttons {
        out[0] += &format!("  ·  {}", tf!("reports {} buttons", n));
    }
    out.push(match &d.serial {
        Some(s) => tf!("Serial number {}", s),
        None => t("No serial number: two identical ones can only be told apart by their USB port.").into(),
    });
    let [resolution, linear, acceleration] = a.pointer_now(m.id);
    if let Some(r) = resolution {
        let speed = number(speed_of(r), 3);
        out.push(match (linear, acceleration) {
            (Some(1), _) => tf!("Pointer now: speed {}, no acceleration", speed),
            (_, Some(v)) => {
                tf!("Pointer now: speed {}, acceleration {}", speed, number(v as f64 / 65536.0, 2))
            }
            _ => tf!("Pointer now: speed {}", speed),
        });
    }
    let rules: Vec<String> = a
        .resolved(d)
        .rules
        .iter()
        .filter_map(|i| a.config().rules.get(*i).map(|r| crate::ui::bind::rule_title(*i, r)))
        .collect();
    out.push(if rules.is_empty() {
        t("No rule applies to it.").into()
    } else {
        tf!("Rules: {}", rules.join(", "))
    });
    out.join("\n")
}

pub fn page() -> Page {
    let b = Builder::default();
    // Remembered by ID, because the list changes when something is plugged in.
    let chosen: Rc<Cell<Option<DeviceId>>> = Rc::default();
    let find = {
        let c = chosen.clone();
        move |a: &App| {
            let mut all = a.mice();
            let i = all.iter().position(|m| Some(m.id) == c.get()).unwrap_or(0);
            (!all.is_empty()).then(|| all.swap_remove(i))
        }
    };
    let current = {
        let find = find.clone();
        move || with(|a| find(a)).flatten().map(|m| m.info)
    };

    let c = chosen.clone();
    let table = List::new(t("Devices"), true, 5, move |i| {
        if let Some(i) = i {
            c.set(with(|a| a.mice().get(i).map(|m| m.id)).flatten());
            with(App::refresh);
        }
    });
    let name = Label::new("", Style::Title);
    let text = Label::new("", Style::Note).selectable();
    let cur = current.clone();
    let own_rule = Button::new(t("Settings for This Device…"), move || {
        if let Some(d) = cur() {
            with(|a| {
                let i = a.rule_for(&d);
                a.interface.select(a, i);
                a.interface.show_settings(a, Some("scrolling"));
            });
        }
    });
    let wheel_text = Label::new("", Style::Body);
    let wheel_note = Label::new("", Style::Note);
    let cur = current.clone();
    let suggest = Button::new(t("Use the Suggestion"), move || {
        if let Some(d) = cur() {
            with(|a| use_suggestion(a, &d));
        }
    });
    let wheel = wide(row(
        16.0,
        Align::Center,
        vec![sections(3.0, vec![wheel_text.view(), wheel_note.view()]), suggest.view()],
    ));

    let (hardware, update_hardware) = hardware(current);
    let about = wide(row(
        18.0,
        Align::Center,
        vec![
            art::portrait().view().width(116.0),
            sections(
                8.0,
                vec![name.view(), text.view(), row(0.0, Align::Center, vec![own_rule.view(), spacer()])],
            ),
        ],
    ));
    let details = sections(26.0, vec![card(vec![about, wheel.clone()]), hardware]);
    let empty = Label::new(t("No mouse is connected. Plug one in, and it appears here."), Style::Note);
    let none = wide(empty.view());
    let (list, d, n) = (table.clone(), details.clone(), none.clone());
    b.on_update(move |cx| {
        let a = cx.app;
        let mice = a.mice();
        let now = find(a);
        d.set_hidden(now.is_none());
        n.set_hidden(!mice.is_empty());
        list.view().set_hidden(mice.is_empty());
        let at = now.as_ref().and_then(|n| mice.iter().position(|m| m.id == n.id));
        let rows = mice.iter().map(|m| Row {
            symbol: if m.info.kind == DeviceKind::Mouse {
                "computermouse"
            } else {
                "rectangle.and.hand.point.up.left"
            },
            title: m.info.name.clone(),
            note: format!("{}  ·  {}", kind_title(&m.info), connection(&m.info)),
            extra: battery(m.battery),
            dim: false,
        });
        list.set(rows.collect(), at);
        let Some(m) = now else { return };
        name.set(&m.info.name);
        text.set(&facts(a, &m));
        wheel.set_hidden(m.info.kind != DeviceKind::Mouse);
        let kind = a.state.borrow().wheel(&Identity::from(&m.info));
        suggest.view().set_hidden(kind.is_none());
        match kind {
            Some(k) => {
                wheel_text.set(t(k.title()));
                wheel_note.set(&format!("{} {}", t(k.reason()), t(k.suggestion().1)));
            }
            None => {
                wheel_text.set(t("Wheel not known yet"));
                wheel_note.set(t("mou finds out while you scroll, and then suggests settings."));
            }
        }
        update_hardware(a, &m);
    });
    let view = sections(26.0, vec![card(vec![sections(0.0, vec![none, table.view()])]), details]);
    Page { view, updates: b.finish() }
}

fn use_suggestion(a: &App, d: &DeviceInfo) {
    let Some(kind) = a.state.borrow().wheel(&Identity::from(d)) else { return };
    let i = a.rule_for(d);
    a.edit(|c| {
        if let Some(r) = c.rules.get_mut(i) {
            use mou_core::config::Merge;
            for axis in [&mut r.scroll.vertical, &mut r.scroll.horizontal] {
                axis.get_or_insert_default().merge(&kind.suggestion().0);
            }
        }
    });
    a.interface.select(a, i);
    a.interface.show_settings(a, Some("scrolling"));
}

/// Settings inside of the device. Only visible if a driver offers them.
fn hardware(
    current: impl Fn() -> Option<DeviceInfo> + Clone + 'static,
) -> (View, impl Fn(&App, &Mouse) + 'static) {
    let set = move |f: &dyn Fn(&mut mou_core::config::HardwareLayer)| {
        if let Some(d) = current() {
            with(|a| {
                let i = a.rule_for(&d);
                a.edit(|c| {
                    if let Some(r) = c.rules.get_mut(i) {
                        f(&mut r.hardware);
                    }
                });
            });
        }
    };
    let about = Label::new("", Style::Body);
    let more = Label::new("", Style::Note);
    let s = set.clone();
    let dpi = Slider::new(t("Sensor resolution"), 50.0, 64_000.0, move |v| {
        // Fine steps make no sense for a sensor.
        s(&|h| h.dpi = Some(((v / 50.0).round() * 50.0) as u32));
    });
    let dpi_text = Label::new("", Style::Body);
    let s = set.clone();
    let hires = Switch::new(t("High-resolution wheel"), move |on| s(&|h| h.high_resolution_wheel = Some(on)));
    let reset = Button::new(t("Leave the Device as It Was"), move || {
        set(&|h| *h = mou_core::config::HardwareLayer::default());
    });
    let dpi_row = line(
        t("Sensor resolution"),
        t("Higher values move the pointer farther and finer."),
        Some(row(8.0, Align::Center, vec![dpi.view(), dpi_text.view()])),
    );
    let hires_row =
        line(t("High-resolution wheel"), t("The wheel reports fractions of a notch."), Some(hires.view()));
    let reset_row = wide(row(8.0, Align::Center, vec![reset.view(), spacer()]));
    let view = section(
        t("Stored in the device"),
        t("Your original values come back when mou is paused, quits, or is removed."),
        card(vec![
            wide(sections(3.0, vec![about.view(), more.view()])),
            dpi_row.clone(),
            hires_row.clone(),
            reset_row.clone(),
        ]),
    );
    let v = view.clone();
    let update = move |a: &App, m: &Mouse| {
        let Some(h) = a.hardware_of(m.id) else { return v.set_hidden(true) };
        v.set_hidden(false);
        let buttons: Vec<&str> = h.buttons.iter().map(|b| b.1.as_str()).collect();
        about.set(&format!("{} ({})", h.name.as_deref().unwrap_or(&m.info.name), h.driver));
        let mut lines = Vec::new();
        if !buttons.is_empty() {
            lines.push(tf!("Special buttons that you can map on the Buttons page: {}", buttons.join(", ")));
        }
        lines.extend(h.problem.clone());
        more.view().set_hidden(lines.is_empty());
        more.set(&lines.join("\n"));
        dpi_row.set_hidden(h.dpi.is_none());
        if let Some((values, now)) = &h.dpi {
            let (lo, hi) = values.bounds();
            dpi.set_range(lo.into(), hi.into());
            let wanted = a.resolved(&m.info).hardware.dpi.map(|w| values.nearest(w));
            dpi.set(wanted.unwrap_or(*now).into());
            dpi_text.set(&format!("{} DPI", wanted.unwrap_or(*now)));
        }
        hires_row.set_hidden(h.high_resolution.is_none());
        hires.set(h.high_resolution == Some(true));
        reset_row.set_hidden(h.dpi.is_none() && h.high_resolution.is_none());
    };
    (view, update)
}
