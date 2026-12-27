//! Connected devices: what they are, what they can do, and settings stored inside of them.

use crate::app::{App, Mouse, speed_of, with};
use crate::ui::bind::Builder;
use crate::ui::window::Page;
use mou_core::hidpp::{Battery, Charging};
use mou_core::text::{number, t};
use mou_core::tf;
use mou_core::types::{DeviceId, DeviceInfo, DeviceKind};
use mou_store::journal::Identity;
use mou_sys::ui::{
    Align, Button, Label, List, Row, Slider, Style, Switch, View, card, empty, line, live_line, padded, row,
    section, sections, spacer, warning, wide,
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

/// What is known about a device, each fact with its name.
#[derive(Clone)]
struct Facts {
    id: Label,
    buttons: (View, Label),
    serial: (View, Label),
    /// Why the serial number matters.
    no_serial: View,
    pointer: (View, Label),
    rules: Label,
}

/// A row with a name on the left and a value on the right.
fn fact(name: &str) -> (View, Label) {
    let l = Label::new("", Style::Body).subdued().selectable().single_line();
    (line(name, "", Some(l.view())), l)
}

impl Facts {
    fn new() -> (Self, Vec<View>) {
        let (id_row, id) = fact(t("Vendor and product"));
        let (buttons, serial, pointer) =
            (fact(t("Buttons")), fact(t("Serial number")), fact(t("Pointer now")));
        let rules = Label::new("", Style::Note);
        let no_serial = line(
            t("Serial number"),
            t("None. Two identical ones can only be told apart by their USB port."),
            None,
        );
        // The first row is always there, so no line is left alone at the top.
        let rows = vec![id_row, pointer.0.clone(), buttons.0.clone(), serial.0.clone(), no_serial.clone()];
        (Self { id, buttons, serial, no_serial, pointer, rules }, rows)
    }

    fn set(&self, a: &App, m: &Mouse) {
        let d = &m.info;
        let show = |(row, label): &(View, Label), text: Option<String>| {
            row.set_hidden(text.is_none());
            label.set(&text.unwrap_or_default());
        };
        self.id.set(&format!("{:04x}:{:04x}", d.vendor, d.product));
        show(&self.buttons, d.buttons.map(|n| n.to_string()));
        show(&self.serial, d.serial.clone());
        // Nobody has two trackpads that they need to tell apart like this.
        self.no_serial.set_hidden(d.serial.is_some() || d.kind != DeviceKind::Mouse);
        let [resolution, linear, acceleration] = a.pointer_now(m.id);
        let pointer = resolution.map(|r| {
            let speed = number(speed_of(r), 3);
            match (linear, acceleration) {
                (Some(1), _) => tf!("Speed {}, no acceleration", speed),
                (_, Some(v)) => {
                    tf!("Speed {}, acceleration {}", speed, number(v as f64 / 65536.0, 2))
                }
                _ => tf!("Speed {}", speed),
            }
        });
        show(&self.pointer, pointer);
        let config = a.config();
        let rules: Vec<String> = a
            .resolved(d)
            .rules
            .iter()
            .filter_map(|i| config.rules.get(*i).map(|r| crate::ui::bind::rule_title(*i, r)))
            .collect();
        self.rules.set(&if rules.is_empty() {
            t("No rule applies to it").into()
        } else {
            tf!("Now it follows: {}", rules.join(", "))
        });
    }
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
    let (facts, rows) = Facts::new();
    let cur = current.clone();
    let own_rule = Button::new(t("Set Up…"), move || {
        if let Some(d) = cur() {
            with(|a| {
                let Some(i) = a.rule_for(&d) else { return };
                a.interface.select(a, i);
                a.interface.show_window(a, Some("scrolling"));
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
        vec![sections(3.0, vec![wheel_text.view(), wheel_note.view()]), b.edits(suggest.view())],
    ));

    let (hardware, update_hardware) = hardware(current);
    // First what can be done, then what the device can do, and the numbers for the curious last.
    let own =
        live_line(t("Settings only for this device"), Some(&facts.rules), Some(b.edits(own_rule.view())));
    let about = sections(8.0, vec![padded(name.view(), 14.0, 0.0), card(vec![own, wheel.clone()])]);
    let details = sections(26.0, vec![about, b.edits(hardware), section(t("Details"), "", card(rows))]);
    let none = empty(
        "computermouse",
        t("No mouse is connected"),
        t("Plug one in or connect it with Bluetooth, and it appears here."),
        vec![],
    );
    let (none, devices) = (card(vec![none]), card(vec![table.view()]));
    let (list, all, d, n) = (table.clone(), devices.clone(), details.clone(), none.clone());
    b.on_update(move |cx| {
        let a = cx.app;
        let mice = a.mice();
        let now = find(a);
        d.set_hidden(now.is_none());
        // A trackpad alone is not what most people open this page for.
        n.set_hidden(mice.iter().any(|m| m.info.kind == DeviceKind::Mouse));
        all.set_hidden(mice.is_empty());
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
            ..Default::default()
        });
        list.set(rows.collect(), at);
        let Some(m) = now else { return };
        name.set(&m.info.name);
        facts.set(a, &m);
        wheel.set_hidden(m.info.kind != DeviceKind::Mouse);
        let wheel_kind = a.state.borrow().wheel(&Identity::from(&m.info));
        suggest.view().set_hidden(wheel_kind.is_none());
        match wheel_kind {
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
    let view = sections(26.0, vec![none, devices, details]);
    Page { view, updates: b.finish() }
}

fn use_suggestion(a: &App, d: &DeviceInfo) {
    let Some(kind) = a.state.borrow().wheel(&Identity::from(d)) else { return };
    let Some(i) = a.rule_for(d) else { return };
    a.edit(|c| {
        if let Some(r) = c.rules.get_mut(i) {
            use mou_core::config::Merge;
            for axis in [&mut r.scroll.vertical, &mut r.scroll.horizontal] {
                axis.get_or_insert_default().merge(&kind.suggestion().0);
            }
        }
    });
    a.interface.select(a, i);
    a.interface.show_window(a, Some("scrolling"));
}

/// Settings inside of the device. Only visible if a driver offers them.
fn hardware(
    current: impl Fn() -> Option<DeviceInfo> + Clone + 'static,
) -> (View, impl Fn(&App, &Mouse) + 'static) {
    let set = move |f: &dyn Fn(&mut mou_core::config::HardwareLayer)| {
        if let Some(d) = current() {
            with(|a| {
                let Some(i) = a.rule_for(&d) else { return };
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
    let problem = Label::new("", Style::Body).selectable();
    let problem_row = wide(warning(&problem));
    let s = set.clone();
    let dpi = Slider::new(t("Sensor resolution"), 50.0, 64_000.0, move |v| {
        // Fine steps make no sense for a sensor.
        s(&|h| h.dpi = Some(((v / 50.0).round() * 50.0) as u32));
    });
    let dpi_text = Label::new("", Style::Number).unbroken();
    let s = set.clone();
    let hires = Switch::new(t("High-resolution wheel"), move |on| s(&|h| h.high_resolution_wheel = Some(on)));
    let reset = Button::new(t("Leave the Device as It Was"), move || {
        set(&|h| *h = mou_core::config::HardwareLayer::default());
    });
    let dpi_row = line(
        t("Sensor resolution"),
        t("Higher values move the pointer farther and finer."),
        Some(row(8.0, Align::Center, vec![dpi.view(), dpi_text.view().width(76.0)])),
    );
    let hires_row =
        line(t("High-resolution wheel"), t("The wheel reports fractions of a notch."), Some(hires.view()));
    let reset_row = wide(row(8.0, Align::Center, vec![reset.view(), spacer()]));
    let view = section(
        t("Stored in the device"),
        t("Your original values come back when mou is paused, quits, or is removed."),
        card(vec![
            wide(sections(3.0, vec![about.view(), more.view()])),
            problem_row.clone(),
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
        more.view().set_hidden(buttons.is_empty());
        more.set(&tf!("Special buttons that you can map on the Buttons page: {}", buttons.join(", ")));
        problem_row.set_hidden(h.problem.is_none());
        problem.set(h.problem.as_deref().unwrap_or_default());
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
