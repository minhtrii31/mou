//! Reads JSON settings with a list of `schemes`, which other mouse software uses, and builds a mou config from it. Whatever has no exact counterpart is
//! reported, so nothing gets lost silently. The original file is only read.

use crate::action::{Action, Command, Distance};
use crate::config::{
    AutoScrollLayer, AutoScrollMode, AxisLayer, BackForward, ButtonLayer, Config, DebounceMode, DeviceMatch,
    Feel, HardwareLayer, Mapping, Mappings, ModifierAction, ModifierLayer, MoveScroll, OrSystem,
    PointerLayer, Rule, ScrollLayer, Smoothing, When,
};
use crate::keys::{Combo, Key};
use crate::text::t;
use crate::tf;
use crate::trigger::{Input, Trigger};
use crate::types::{Button, DeviceKind, Dir, Mods};
use serde_json::{Map, Value};
use std::fmt;

/// Something the user should know about the import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// Where it is in the original, for example `schemes[0].scrolling.smoothed`.
    pub path: String,
    pub message: String,
    /// False if a similar setting was used instead.
    pub lost: bool,
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    pub config: Config,
    pub notes: Vec<Note>,
}

type Object = Map<String, Value>;

pub fn import(text: &str) -> Result<Import, String> {
    let json = strip_comments(text);
    let root: Value = serde_json::from_str(&json).map_err(|e| {
        tf!("this is not a valid JSON file (line {}, column {}): {}", e.line(), e.column(), e)
    })?;
    let root = root.as_object().ok_or("this file does not fit: it should start with {")?;
    let mut notes = Notes(Vec::new());
    let mut config = Config::default();
    let mut fields = Fields::new(root, String::new());
    fields.ignore("$schema");
    let schemes = fields.take("schemes");
    fields.finish(&mut notes);
    let schemes = match schemes {
        None => &[][..],
        Some(Value::Array(a)) => a,
        Some(_) => return Err(t("this file does not fit: `schemes` should be a list").into()),
    };
    for (i, s) in schemes.iter().enumerate() {
        let path = format!("schemes[{i}]");
        match s.as_object() {
            Some(s) => scheme(s, &path, i, &mut config, &mut notes),
            None => notes.lost(path, t("this is not a scheme")),
        }
    }
    Ok(Import { config, notes: notes.0 })
}

struct Notes(Vec<Note>);

impl Notes {
    fn lost(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.0.push(Note { path: path.into(), message: message.into(), lost: true });
    }
    fn similar(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.0.push(Note { path: path.into(), message: message.into(), lost: false });
    }
}

/// An object whose unread fields get reported.
struct Fields<'a> {
    object: &'a Object,
    path: String,
    read: Vec<&'static str>,
}

impl<'a> Fields<'a> {
    fn new(object: &'a Object, path: String) -> Self {
        Self { object, path, read: Vec::new() }
    }

    fn at(&self, key: &str) -> String {
        if self.path.is_empty() { key.to_string() } else { format!("{}.{key}", self.path) }
    }

    fn take(&mut self, key: &'static str) -> Option<&'a Value> {
        self.read.push(key);
        self.object.get(key).filter(|v| !v.is_null())
    }

    fn ignore(&mut self, key: &'static str) {
        self.read.push(key);
    }

    fn bool(&mut self, key: &'static str, notes: &mut Notes) -> Option<bool> {
        let v = self.take(key)?;
        if v.as_bool().is_none() {
            notes.lost(self.at(key), t("expected true or false"));
        }
        v.as_bool()
    }

    fn number(&mut self, key: &'static str, notes: &mut Notes) -> Option<f64> {
        let v = self.take(key)?;
        if v.as_f64().is_none() {
            notes.lost(self.at(key), t("expected a number"));
        }
        v.as_f64()
    }

    fn string(&mut self, key: &'static str, notes: &mut Notes) -> Option<&'a str> {
        let v = self.take(key)?;
        if v.as_str().is_none() {
            notes.lost(self.at(key), t("expected text"));
        }
        v.as_str()
    }

    fn object(&mut self, key: &'static str, notes: &mut Notes) -> Option<Fields<'a>> {
        let v = self.take(key)?;
        match v.as_object() {
            Some(o) => Some(Fields::new(o, self.at(key))),
            None => {
                notes.lost(self.at(key), t("expected a group of settings"));
                None
            }
        }
    }

    fn finish(self, notes: &mut Notes) {
        for k in self.object.keys().filter(|k| !self.read.contains(&k.as_str())) {
            notes.lost(self.at(k), t("mou does not know this setting"));
        }
    }
}

fn clamp(v: f64, lo: f64, hi: f64, path: String, notes: &mut Notes) -> f64 {
    let c = v.clamp(lo, hi);
    if c != v {
        notes.similar(path, tf!("{} was limited to {}", v, c));
    }
    c
}

fn scheme(s: &Object, path: &str, index: usize, config: &mut Config, notes: &mut Notes) {
    let mut f = Fields::new(s, path.to_string());
    let conditions = f.take("if");
    let mut rule = Rule::default();
    if let Some(s) = f.object("scrolling", notes) {
        rule.scroll = scrolling(s, notes);
    }
    if let Some(p) = f.object("pointer", notes) {
        pointer(p, &mut rule, notes);
    }
    if let Some(b) = f.object("buttons", notes) {
        rule.buttons = buttons(b, notes);
    }
    if let Some(mut l) = f.object("logitech", notes) {
        rule.hardware.high_resolution_wheel = l.bool("highResolutionWheel", notes);
        l.finish(notes);
    }
    f.finish(notes);

    let at = format!("{path}.if");
    let conditions: Vec<Option<When>> = match conditions {
        None => vec![Some(When::default())],
        Some(Value::Array(list)) if list.is_empty() => vec![Some(When::default())],
        Some(Value::Array(list)) => {
            list.iter().enumerate().map(|(i, c)| condition(c, &format!("{at}[{i}]"), notes)).collect()
        }
        Some(c) => vec![condition(c, &at, notes)],
    };
    let several = conditions.len() > 1;
    for (n, when) in conditions.into_iter().enumerate() {
        // Without a usable condition the rule would apply too widely.
        let Some(when) = when else { continue };
        let name = match (&when.device.name, when.device.kind, when.app.first()) {
            (_, _, Some(app)) => tf!("Imported: {}", app),
            (Some(d), ..) => tf!("Imported: {}", d),
            (_, Some(k), _) => tf!(
                "Imported: {}",
                if k == crate::types::DeviceKind::Mouse { t("all mice") } else { t("all trackpads") }
            ),
            _ => tf!("Imported: scheme {}", index + 1),
        };
        let taken = |n: &str| config.rules.iter().any(|r| r.name == n);
        let name = if several || taken(&name) { format!("{name} ({}.{})", index + 1, n + 1) } else { name };
        config.rules.push(Rule { name, when, ..rule.clone() });
    }
}

fn condition(c: &Value, path: &str, notes: &mut Notes) -> Option<When> {
    let Some(o) = c.as_object() else {
        notes.lost(path, t("this condition cannot be read, so the scheme was left out"));
        return None;
    };
    let mut f = Fields::new(o, path.to_string());
    let mut w = When::default();
    let mut usable = true;
    if let Some(mut d) = f.object("device", notes) {
        w.device = DeviceMatch {
            vendor: id(d.take("vendorID"), &d.at("vendorID"), notes),
            product: id(d.take("productID"), &d.at("productID"), notes),
            name: d.string("productName", notes).map(Into::into),
            serial: d.string("serialNumber", notes).map(Into::into),
            ..Default::default()
        };
        let kind = |v: &Value| match v.as_str() {
            Some("mouse") => Some(DeviceKind::Mouse),
            Some("trackpad") => Some(DeviceKind::Trackpad),
            _ => None,
        };
        w.device.kind = match d.take("category") {
            Some(Value::Array(a)) if a.len() == 1 => kind(&a[0]),
            // Both kinds together are no condition.
            None | Some(Value::Array(_)) => None,
            Some(v) => kind(v),
        };
        d.finish(notes);
    }
    let app = f.string("app", notes);
    let process = f.string("processName", notes);
    let executable = f.string("processPath", notes);
    // The other format wants all of them to match, mou accepts any of the list. The most exact one is enough.
    let chosen = executable.or(app).or(process);
    w.app.extend(chosen.map(Into::into));
    if [app, process, executable].iter().flatten().count() > 1 {
        notes.similar(path, tf!("only `{}` is used to recognize the app", chosen.unwrap_or_default()));
    }
    for key in ["parentApp", "groupApp"] {
        if f.take(key).is_some() {
            notes.lost(
                f.at(key),
                t("mou cannot match parent or group apps, so the scheme was left out for this condition"),
            );
            usable = false;
        }
    }
    w.display.extend(f.string("display", notes).map(Into::into));
    f.finish(notes);
    usable.then_some(w)
}

/// A number, or text such as `0x046d`.
fn id(v: Option<&Value>, path: &str, notes: &mut Notes) -> Option<u32> {
    let v = v?;
    let n = v.as_u64().and_then(|n| u32::try_from(n).ok()).or_else(|| {
        let s = v.as_str()?;
        match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => s.parse().ok(),
        }
    });
    if n.is_none() {
        notes.lost(path, t("this is not a device number"));
    }
    n
}

// ---- scrolling ----

/// Reads a setting that is either one value or `{ vertical, horizontal }`.
fn both<'a>(f: &mut Fields<'a>, key: &'static str) -> [Option<(&'a Value, String)>; 2] {
    let Some(v) = f.take(key) else { return [None, None] };
    let path = f.at(key);
    if let Some(o) = v.as_object().filter(|o| o.contains_key("vertical") || o.contains_key("horizontal")) {
        ["vertical", "horizontal"]
            .map(|k| o.get(k).filter(|v| !v.is_null()).map(|v| (v, format!("{path}.{k}"))))
    } else {
        [Some((v, path.clone())), Some((v, path))]
    }
}

fn scrolling(mut f: Fields<'_>, notes: &mut Notes) -> ScrollLayer {
    let mut out = ScrollLayer::default();
    let mut axes = [AxisLayer::default(), AxisLayer::default()];
    for (i, v) in both(&mut f, "reverse").into_iter().enumerate() {
        axes[i].reverse = v.and_then(|(v, _)| v.as_bool());
    }
    for (i, v) in both(&mut f, "distance").into_iter().enumerate() {
        axes[i].distance = v.and_then(|(v, p)| distance(v, &p, notes));
    }
    // The other format multiplies a notch by its `acceleration`. That is what mou calls speed.
    for (i, v) in both(&mut f, "acceleration").into_iter().enumerate() {
        if let Some((n, p)) = v.and_then(|(v, p)| Some((v.as_f64()?, p))) {
            axes[i].speed = Some(clamp(n, 0.01, 20.0, p, notes));
        }
    }
    let speeds = both(&mut f, "speed");
    let mut last = String::new();
    for (v, p) in speeds.into_iter().flatten() {
        if v.as_f64().is_some_and(|n| n != 0.0) && p != last {
            notes.lost(
                p.clone(),
                t("a fixed extra distance per notch has no counterpart; adjust the speed or distance"),
            );
            last = p;
        }
    }
    let mut last = String::new();
    for (i, v) in both(&mut f, "smoothed").into_iter().enumerate() {
        let Some((Value::Object(o), p)) = v else { continue };
        let first = p != last;
        last.clone_from(&p);
        let mut quiet = Notes(Vec::new());
        smoothed(Fields::new(o, p), &mut axes[i], &mut out, if first { notes } else { &mut quiet });
    }
    let mut mods: [Option<ModifierLayer>; 2] = [None, None];
    let mut last = String::new();
    for (i, v) in both(&mut f, "modifiers").into_iter().enumerate() {
        let Some((Value::Object(o), p)) = v else { continue };
        let first = p != last;
        last.clone_from(&p);
        let mut quiet = Notes(Vec::new());
        mods[i] = Some(modifiers(Fields::new(o, p), if first { notes } else { &mut quiet }));
    }
    let [v, h] = mods;
    if v.is_some() && h.is_some() && v != h {
        notes.similar(
            f.at("modifiers"),
            t("mou uses the same modifier keys for both directions; the vertical ones were taken"),
        );
    }
    out.modifiers = v.or(h).filter(|m| *m != ModifierLayer::default());
    f.finish(notes);
    let [v, h] = axes.map(|a| (a != AxisLayer::default()).then_some(a));
    (out.vertical, out.horizontal) = (v, h);
    out
}

fn distance(v: &Value, path: &str, notes: &mut Notes) -> Option<Distance> {
    let text = match v {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.trim().to_string(),
        _ => String::new(),
    };
    let parsed = match text.as_str() {
        "auto" => Ok(Distance::System),
        s if s.ends_with("px") => s.parse(),
        s => format!("{s} lines").parse(),
    };
    parsed.map_err(|_| notes.lost(path, tf!("the distance `{}` cannot be used", text))).ok()
}

/// mou has the same characters and numbers, so scrolling feels as before.
fn smoothed(mut f: Fields<'_>, axis: &mut AxisLayer, scroll: &mut ScrollLayer, notes: &mut Notes) {
    let enabled = f.bool("enabled", notes).unwrap_or(true);
    let preset = f.string("preset", notes).unwrap_or("easeInOut");
    let kind = match preset {
        "custom" => Smoothing::Custom,
        "linear" => Smoothing::Linear,
        "easeIn" => Smoothing::EaseIn,
        "easeOut" => Smoothing::EaseOut,
        "easeInOut" => Smoothing::EaseInOut,
        "quadratic" => Smoothing::Quadratic,
        "cubic" => Smoothing::Cubic,
        "quartic" => Smoothing::Quartic,
        "easeOutCubic" => Smoothing::EaseOutCubic,
        "easeInOutCubic" => Smoothing::EaseInOutCubic,
        "easeOutQuartic" => Smoothing::EaseOutQuartic,
        "easeInOutQuartic" => Smoothing::EaseInOutQuartic,
        "smooth" => Smoothing::Smooth,
        other => {
            notes.lost(f.at("preset"), tf!("mou has no counterpart for `{}`", other));
            Smoothing::EaseInOut
        }
    };
    // These are the numbers that this format takes for those that are missing.
    let mut number = |key: &'static str, missing: f64, hi: f64| {
        let v = f.number(key, notes).unwrap_or(missing);
        clamp(v, 0.0, hi, f.at(key), notes)
    };
    let feel = Feel {
        response: number("response", 0.45, 2.0),
        speed: number("speed", 1.0, 8.0),
        acceleration: number("acceleration", 1.2, 8.0),
        inertia: number("inertia", 0.65, 8.0),
    };
    let bouncing = f.bool("bouncing", notes).unwrap_or(true);
    f.finish(notes);
    axis.smooth = Some(if enabled { kind } else { Smoothing::Off });
    if enabled {
        axis.feel = (feel != kind.feel()).then_some(feel);
        scroll.elastic = Some(scroll.elastic.unwrap_or(true) && bouncing);
    }
}

fn modifiers(mut f: Fields<'_>, notes: &mut Notes) -> ModifierLayer {
    let mut read = |key: &'static str| {
        let mut a = f.object(key, notes)?;
        let kind = a.string("type", notes)?;
        let scale = a.number("scale", notes);
        Some(match kind {
            "none" | "auto" => ModifierAction::Default,
            "ignore" => ModifierAction::Ignore,
            "alterOrientation" => ModifierAction::SwitchAxis,
            "changeSpeed" => {
                ModifierAction::Speed(clamp(scale.unwrap_or(1.0), 0.01, 20.0, a.at("scale"), notes))
            }
            "zoom" => ModifierAction::Zoom,
            "zoomReversed" => ModifierAction::ZoomReversed,
            "pinchZoom" => ModifierAction::Pinch,
            "pinchZoomReversed" => ModifierAction::PinchReversed,
            other => {
                notes.lost(a.at("type"), tf!("mou has no counterpart for `{}`", other));
                return None;
            }
        })
    };
    let layer = ModifierLayer {
        cmd: read("command"),
        shift: read("shift"),
        option: read("option"),
        ctrl: read("control"),
    };
    f.finish(notes);
    layer
}

// ---- pointer ----

fn pointer(mut f: Fields<'_>, rule: &mut Rule, notes: &mut Notes) {
    let mut out = PointerLayer::default();
    let mut value = |f: &mut Fields<'_>, key: &'static str, hi: f64| {
        let v = f.take(key)?;
        if v.as_str() == Some("unset") {
            return Some(OrSystem::System);
        }
        match v.as_f64() {
            Some(n) => Some(OrSystem::Value(clamp(n, 0.0, hi, f.at(key), notes))),
            None => {
                notes.lost(f.at(key), t("expected a number"));
                None
            }
        }
    };
    out.speed = value(&mut f, "speed", 1.0);
    out.acceleration = value(&mut f, "acceleration", 20.0);
    out.linear = f.bool("disableAcceleration", notes);
    out.focus_follows_pointer = f.bool("focusFollowsMouse", notes);
    if out.focus_follows_pointer == Some(true) {
        out.focus_delay_ms = Some(0);
    }
    if let Some(dpi) = f.number("hardwareDPI", notes) {
        rule.hardware = HardwareLayer {
            dpi: Some(clamp(dpi, 50.0, 64_000.0, f.at("hardwareDPI"), notes) as u32),
            ..rule.hardware.clone()
        };
    }
    let redirects = f.bool("redirectsToScroll", notes);
    let trigger = f.object("redirectsToScrollTrigger", notes);
    out.move_to_scroll = match (redirects, trigger) {
        (Some(true), Some(mut t)) => {
            let path = t.path.clone();
            let button = t
                .object("input", notes)
                .and_then(|mut i| i.take("button").and_then(|b| button(b, &path, notes)));
            let mods = modifier_list(t.take("modifiers"));
            t.finish(notes);
            button.map(|b| MoveScroll::Hold(Trigger { mods, ..Trigger::button(b) }))
        }
        (Some(true), None) => Some(MoveScroll::Always),
        (Some(false), _) => Some(MoveScroll::Off),
        (None, _) => None,
    };
    f.finish(notes);
    rule.pointer = out;
}

// ---- buttons ----

fn button(v: &Value, path: &str, notes: &mut Notes) -> Option<Button> {
    if let Some(n) = v.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n < 32) {
        return Some(Button(n));
    }
    let control = v.as_object().and_then(|o| {
        if o.contains_key("productID") || o.contains_key("serialNumber") {
            notes.similar(path, t("a Logitech button is now recognized on every device this rule is for"));
        }
        u16::try_from(o.get("controlID")?.as_u64()?).ok()
    });
    if control.is_none() {
        notes.lost(path, t("this button cannot be read"));
    }
    control.map(Button::special)
}

fn button_list(v: Option<&Value>, path: &str, notes: &mut Notes) -> Vec<Button> {
    let mut out: Vec<Button> =
        v.and_then(Value::as_array).into_iter().flatten().filter_map(|b| button(b, path, notes)).collect();
    out.sort();
    out.dedup();
    out
}

fn modifier_list(v: Option<&Value>) -> Mods {
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| Mods::parse_one(m.as_str()?))
        .fold(Mods::NONE, Mods::with)
}

/// Modifier keys written as separate true/false fields.
fn modifier_flags(f: &mut Fields<'_>) -> Mods {
    [("command", Mods::CMD), ("shift", Mods::SHIFT), ("option", Mods::OPTION), ("control", Mods::CTRL)]
        .into_iter()
        .filter(|(k, _)| f.take(k).and_then(Value::as_bool) == Some(true))
        .fold(Mods::NONE, |a, (_, m)| a.with(m))
}

fn buttons(mut f: Fields<'_>, notes: &mut Notes) -> ButtonLayer {
    let mut out = ButtonLayer {
        swap_left_right: f.bool("switchPrimaryButtonAndSecondaryButtons", notes),
        ..Default::default()
    };
    if let Some(v) = f.take("universalBackForward") {
        out.back_forward = match (v.as_bool(), v.as_str()) {
            (Some(true), _) | (_, Some("both")) => Some(BackForward::Both),
            (Some(false), _) | (_, Some("none")) => Some(BackForward::Off),
            (_, Some("backOnly")) => Some(BackForward::Back),
            (_, Some("forwardOnly")) => Some(BackForward::Forward),
            _ => {
                notes.lost(f.at("universalBackForward"), t("this value cannot be read"));
                None
            }
        };
    }
    if let Some(mut s) = f.object("swipe", notes) {
        let at = s.at("threshold");
        out.swipe_distance =
            s.number("threshold", notes).map(|n| clamp(n, 10.0, 200.0, at, notes).round() as u32);
        out.swipe_locks_pointer = s.bool("lockPointer", notes);
        s.finish(notes);
    }
    if let Some(mut d) = f.object("clickDebouncing", notes) {
        let mode = d.string("mode", notes);
        let at = d.at("timeout");
        let timeout = d.number("timeout", notes).map(|n| clamp(n, 0.0, 500.0, at, notes).round() as u32);
        d.ignore("resetTimerOnMouseUp");
        if mode == Some("libinput") {
            out.debounce_ms = Some(25);
            out.debounce_mode = Some(DebounceMode::Steady);
            notes.similar(d.at("mode"), t("became mou's steady debouncing with 25 ms"));
        } else {
            out.debounce_ms = timeout;
        }
        let list = button_list(d.take("buttons"), &d.at("buttons"), notes);
        out.debounce_buttons = (!list.is_empty() && mode != Some("libinput")).then_some(list);
        d.finish(notes);
    }
    if let Some(a) = f.object("autoScroll", notes) {
        out.auto_scroll = Some(auto_scroll(a, notes));
    }
    let mut map: Vec<Mapping> = Vec::new();
    let mut add = |m: Mapping, path: &str, notes: &mut Notes| match m.check() {
        Err(e) => notes.lost(path, e),
        Ok(()) => match map.iter_mut().find(|o| o.trigger == m.trigger) {
            Some(o) => *o = m,
            None => map.push(m),
        },
    };
    if let Some(mut g) = f.object("gesture", notes) {
        let path = g.path.clone();
        if let Some(m) = old_gesture(&mut g, &mut out, notes) {
            add(m, &path, notes);
        }
        g.finish(notes);
    }
    let at = f.at("mappings");
    match f.take("mappings") {
        None => {}
        Some(Value::Array(list)) => {
            for (i, m) in list.iter().enumerate() {
                let path = format!("{at}[{i}]");
                let Some(o) = m.as_object() else {
                    notes.lost(path, t("this mapping cannot be read"));
                    continue;
                };
                let fields = Fields::new(o, path.clone());
                let m = if o.contains_key("trigger") {
                    mapping(fields, notes)
                } else {
                    old_mapping(fields, notes)
                };
                if let Some(m) = m {
                    add(m, &path, notes);
                }
            }
        }
        Some(_) => notes.lost(at, t("expected a list")),
    }
    out.map = (!map.is_empty()).then_some(Mappings(map));
    f.finish(notes);
    out
}

fn auto_scroll(mut a: Fields<'_>, notes: &mut Notes) -> AutoScrollLayer {
    let mut out = AutoScrollLayer { enabled: a.bool("enabled", notes), ..Default::default() };
    let modes: Vec<&str> = match a.take("mode") {
        Some(Value::Array(l)) => l.iter().filter_map(Value::as_str).collect(),
        Some(v) => v.as_str().into_iter().collect(),
        None => vec![],
    };
    out.mode = match (modes.contains(&"toggle"), modes.contains(&"hold")) {
        (true, true) => Some(AutoScrollMode::Both),
        (false, true) => Some(AutoScrollMode::Hold),
        // The default there; the default here is holding.
        _ => Some(AutoScrollMode::Toggle),
    };
    if a.string("toggleActivation", notes) == Some("longPress") {
        notes.similar(a.at("toggleActivation"), t("auto scroll starts with a short click in mou"));
    }
    out.reverse = a.bool("reverse", notes);
    if let Some(mut t) = a.object("trigger", notes) {
        let path = t.at("button");
        let mods = modifier_flags(&mut t);
        out.trigger = t
            .take("button")
            .and_then(|b| button(b, &path, notes))
            .map(|b| Trigger { mods, ..Trigger::button(b) })
            .filter(|t| t.check().is_ok());
        t.finish(notes);
    }
    a.finish(notes);
    out
}

fn mapping(mut f: Fields<'_>, notes: &mut Notes) -> Option<Mapping> {
    let path = f.path.clone();
    let mut trigger = f.object("trigger", notes)?;
    let mods = modifier_list(trigger.take("modifiers"));
    let hold = button_list(trigger.take("whileHeld"), &trigger.at("whileHeld"), notes);
    let mut members = button_list(trigger.take("simultaneous"), &trigger.at("simultaneous"), notes);
    let mut i = trigger.object("input", notes)?;
    let wheel = i.take("wheel").and_then(Value::as_str).and_then(Dir::parse);
    let main = i.take("button");
    i.finish(notes);
    trigger.finish(notes);
    let input = match (wheel, main) {
        (Some(d), _) => Input::Wheel(d),
        (None, Some(b)) => {
            members.push(button(b, &path, notes)?);
            members.sort();
            members.dedup();
            Input::Buttons(members)
        }
        _ => {
            notes.lost(path, t("the trigger cannot be read"));
            return None;
        }
    };
    let mut m = Mapping::new(Trigger { mods, hold, input });
    if wheel.is_some() {
        m.action = f.take("action").and_then(|a| action(a, &f.at("action"), notes));
        f.finish(notes);
        return m.action.is_some().then_some(m);
    }
    let mut o = f.object("outcomes", notes)?;
    if let Some(mut p) = o.object("press", notes) {
        m.press = p.take("action").and_then(|a| action(a, &p.at("action"), notes));
        m.repeat = p.string("behavior", notes) == Some("repeat") && m.press.is_some();
        p.finish(notes);
    }
    let mut read =
        |f: &mut Fields<'_>, key: &'static str| f.take(key).and_then(|a| action(a, &f.at(key), notes));
    m.click = read(&mut o, "shortPress");
    m.long = read(&mut o, "longPress");
    if let Some(mut s) = o.object("swipe", &mut Notes(Vec::new())) {
        m.swipe_up = read(&mut s, "up");
        m.swipe_down = read(&mut s, "down");
        m.swipe_left = read(&mut s, "left");
        m.swipe_right = read(&mut s, "right");
        s.finish(notes);
    }
    o.finish(notes);
    f.finish(notes);
    let empty = m.press.is_none() && m.click.is_none() && m.long.is_none() && !m.has_swipe();
    // What was wrong with the actions has been reported already.
    (!empty).then_some(m)
}

/// The flat format of older versions.
fn old_mapping(mut f: Fields<'_>, notes: &mut Notes) -> Option<Mapping> {
    let path = f.path.clone();
    let mods = modifier_flags(&mut f);
    let repeat = f.bool("repeat", notes) == Some(true);
    f.ignore("hold");
    let act = match f.take("action") {
        Some(a) => action(a, &f.at("action"), notes)?,
        None => Action::Default,
    };
    let scroll = f.take("scroll").and_then(Value::as_str).and_then(Dir::parse);
    let main = f.take("button");
    f.finish(notes);
    let input = match (scroll, main) {
        (Some(d), _) => Input::Wheel(d),
        (None, Some(b)) => Input::Buttons(vec![button(b, &path, notes)?]),
        _ => {
            notes.lost(path, t("the trigger cannot be read"));
            return None;
        }
    };
    let mut m = Mapping::new(Trigger { mods, hold: vec![], input });
    if scroll.is_some() {
        m.action = Some(act);
    } else {
        m.press = Some(act);
        m.repeat = repeat;
    }
    Some(m)
}

fn old_gesture(g: &mut Fields<'_>, out: &mut ButtonLayer, notes: &mut Notes) -> Option<Mapping> {
    let enabled = g.bool("enabled", notes) == Some(true);
    let threshold = g.number("threshold", notes);
    g.ignore("deadZone");
    g.ignore("cooldownMs");
    let old_button = g.take("button");
    let trigger = g.object("trigger", notes);
    let actions = g.object("actions", notes);
    if !enabled {
        return None;
    }
    if let Some(t) = threshold {
        out.swipe_distance.get_or_insert(t.clamp(10.0, 200.0).round() as u32);
    }
    let path = g.path.clone();
    let (b, mods) = match trigger {
        Some(mut t) => {
            let mods = modifier_flags(&mut t);
            (t.take("button"), mods)
        }
        None => (old_button, Mods::NONE),
    };
    let b = b.map_or(Some(Button::MIDDLE), |b| button(b, &path, notes))?;
    let mut m = Mapping::new(Trigger { mods, ..Trigger::button(b) });
    let mut actions = actions;
    let mut read = |key: &'static str, default: Command| match actions
        .as_mut()
        .and_then(|a| Some((a.take(key)?, a.at(key))))
    {
        Some((v, path)) => action(v, &path, notes),
        None => Some(Action::Command(default)),
    };
    m.swipe_left = read("left", Command::SpaceLeft);
    m.swipe_right = read("right", Command::SpaceRight);
    m.swipe_up = read("up", Command::MissionControl);
    m.swipe_down = read("down", Command::AppExpose);
    Some(m)
}

fn action(v: &Value, path: &str, notes: &mut Notes) -> Option<Action> {
    use Command as C;
    if let Some(o) = v.as_object() {
        if let Some(c) = o.get("run").and_then(Value::as_str) {
            if c.trim().is_empty() {
                notes.lost(path, t("the command is empty"));
                return None;
            }
            return Some(Action::Run(c.trim().into()));
        }
        if let Some(keys) = o.get("keyPress").and_then(Value::as_array) {
            return combo(keys, path, notes).map(Action::Keys);
        }
        for (key, dir) in WHEEL_ACTIONS {
            if let Some(d) = o.get(key) {
                return distance(d, path, notes).map(|d| Action::Scroll(dir, d));
            }
        }
    }
    let name = v.as_str().unwrap_or_default();
    if let Some((_, dir)) = WHEEL_ACTIONS.iter().find(|(k, _)| *k == name) {
        return Some(Action::Scroll(*dir, Distance::System));
    }
    Some(match name {
        "auto" => Action::Default,
        "none" => Action::Nothing,
        "missionControl" => Action::Command(C::MissionControl),
        "missionControl.spaceLeft" => Action::Command(C::SpaceLeft),
        "missionControl.spaceRight" => Action::Command(C::SpaceRight),
        "appExpose" => Action::Command(C::AppExpose),
        "launchpad" => Action::Command(C::Launchpad),
        "showDesktop" => Action::Command(C::ShowDesktop),
        "lookUpAndDataDetectors" => Action::Command(C::LookUp),
        "smartZoom" => Action::Command(C::SmartZoom),
        "window.maximize" => Action::Command(C::Maximize),
        "window.minimize" => Action::Command(C::Minimize),
        "display.brightnessUp" => Action::Command(C::BrightnessUp),
        "display.brightnessDown" => Action::Command(C::BrightnessDown),
        "media.volumeUp" => Action::Command(C::VolumeUp),
        "media.volumeDown" => Action::Command(C::VolumeDown),
        "media.mute" => Action::Command(C::Mute),
        "media.playPause" => Action::Command(C::PlayPause),
        "media.next" => Action::Command(C::NextTrack),
        "media.previous" => Action::Command(C::PreviousTrack),
        "media.fastForward" => Action::Command(C::NextTrack),
        "media.rewind" => Action::Command(C::PreviousTrack),
        "keyboard.brightnessUp" => Action::Command(C::KeyboardBrightnessUp),
        "keyboard.brightnessDown" => Action::Command(C::KeyboardBrightnessDown),
        "mouse.button.left" => Action::Button(Button::LEFT),
        "mouse.button.left.double" => Action::DoubleClick,
        "mouse.button.middle" => Action::Button(Button::MIDDLE),
        "mouse.button.right" => Action::Button(Button::RIGHT),
        "mouse.button.back" => Action::Button(Button::BACK),
        "mouse.button.forward" => Action::Button(Button::FORWARD),
        _ => {
            notes.lost(path, tf!("mou does not know the action {}", v));
            return None;
        }
    })
}

const WHEEL_ACTIONS: [(&str, Dir); 4] = [
    ("mouse.wheel.scrollUp", Dir::Up),
    ("mouse.wheel.scrollDown", Dir::Down),
    ("mouse.wheel.scrollLeft", Dir::Left),
    ("mouse.wheel.scrollRight", Dir::Right),
];

fn combo(keys: &[Value], path: &str, notes: &mut Notes) -> Option<Combo> {
    let mut out: Vec<Key> = Vec::new();
    for k in keys {
        let name = k.as_str().unwrap_or_default();
        let key = match KEY_NAMES.iter().find(|(theirs, _)| *theirs == name) {
            Some((_, ours)) => ours.parse(),
            None => name.parse::<Key>(),
        };
        match key {
            Ok(k) if !out.contains(&k) => out.push(k),
            Ok(_) => {}
            Err(_) => {
                notes.lost(path, tf!("mou does not know the key {}", k));
                return None;
            }
        }
    }
    if out.is_empty() {
        notes.lost(path, t("the shortcut has no keys"));
        return None;
    }
    Some(Combo::new(out))
}

/// Keys that have another name there.
const KEY_NAMES: [(&str, &str); 24] = [
    // Their names for these two keys are the other way round.
    ("delete", "backspace"),
    ("backspace", "delete"),
    ("capsLock", "caps-lock"),
    ("commandRight", "right-cmd"),
    ("shiftRight", "right-shift"),
    ("optionRight", "right-option"),
    ("controlRight", "right-ctrl"),
    ("arrowLeft", "arrow-left"),
    ("arrowRight", "arrow-right"),
    ("arrowUp", "arrow-up"),
    ("arrowDown", "arrow-down"),
    ("pageUp", "page-up"),
    ("pageDown", "page-down"),
    ("numpadPlus", "numpad-plus"),
    ("numpadMinus", "numpad-minus"),
    ("numpadMultiply", "numpad-multiply"),
    ("numpadDivide", "numpad-divide"),
    ("numpadEnter", "numpad-enter"),
    ("numpadEquals", "numpad-equal"),
    ("numpadDecimal", "numpad-decimal"),
    ("numpadClear", "numpad-clear"),
    ("enter", "return"),
    ("command", "cmd"),
    ("control", "ctrl"),
];

/// The format allows `//` and `/* */` comments and trailing commas. Positions are kept.
fn strip_comments(text: &str) -> String {
    let mut out: Vec<char> = Vec::with_capacity(text.len());
    let chars: Vec<char> = text.strip_prefix('\u{feff}').unwrap_or(text).chars().collect();
    let mut i = 0;
    let mut in_string = false;
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    while i < chars.len() {
        let (c, next) = (chars[i], chars.get(i + 1).copied());
        if in_string {
            out.push(c);
            if c == '\\' {
                out.extend(next);
                i += 1;
            } else if c == '"' {
                in_string = false;
            }
            i += 1;
        } else if c == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                out.push(' ');
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                out.push(blank(chars[i]));
                i += 1;
            }
            let end = 2.min(chars.len() - i);
            out.extend(std::iter::repeat_n(' ', end));
            i += end;
        } else {
            if c == '"' {
                in_string = true;
            } else if (c == ']' || c == '}')
                && let Some(p) = out.iter().rposition(|c| !c.is_whitespace())
                && out[p] == ','
            {
                out[p] = ' ';
            }
            out.push(c);
            i += 1;
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests;
