//! Connects controls with fields of a rule. A control always shows the value that counts:
//!
//! - the rule's own one, with a button that takes it out of the rule,
//! - otherwise the one from a rule above, with the name of that rule,
//! - otherwise the default.

use crate::app::{App, act, with};
use mou_core::config::{Config, Rule};
use mou_core::resolve::{Above, above};
use mou_core::text::{number, t};
use mou_core::tf;
use mou_core::types::DeviceKind;
use mou_sys::ui::{
    Align, Button, Disclosure, Label, Popup, Slider, Style, Switch, TextField, View, line, line_from, row,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What the controls are updated from.
pub struct Cx<'a> {
    pub app: &'a App,
    pub config: &'a Config,
    pub selected: usize,
    /// The chosen rule with nothing but its own settings.
    pub own: Rule,
    pub above: Above,
    /// The settings that count where the rule applies: its own on top of those from above.
    pub all: Rule,
}

impl<'a> Cx<'a> {
    pub fn new(app: &'a App, config: &'a Config, selected: usize) -> Self {
        let own = config.rules.get(selected).cloned().unwrap_or_default();
        let above = above(config, selected, kind_of(app, &own));
        let mut all = above.settings.clone();
        all.add_settings(&own);
        Self { app, config, selected, own, above, all }
    }

    /// The value that counts, if any rule sets one.
    pub fn get<T: 'static>(&self, f: &Field<T>) -> Option<T> {
        f.get(&self.all)
    }

    /// The name of the rule above that a value comes from. `None` if it is the rule's own, or the default.
    pub fn source<T: 'static>(&self, f: &Field<T>) -> Option<String> {
        if f.get(&self.own).is_some() {
            return None;
        }
        self.origin(|r| f.get(r).is_some())
    }

    /// The name of the last rule above that sets something.
    pub fn origin(&self, sets: impl Fn(&Rule) -> bool) -> Option<String> {
        let rules = self.above.rules.iter().rev().filter_map(|i| Some((*i, self.config.rules.get(*i)?)));
        rules.into_iter().find(|(_, r)| sets(r)).map(|(i, r)| rule_title(i, r))
    }
}

/// What a rule is for: the kind of its device, and a mouse if it does not say.
fn kind_of(app: &App, r: &Rule) -> DeviceKind {
    let d = &r.when.device;
    let connected = || app.mice().into_iter().find(|m| !d.is_empty() && d.matches(&m.info));
    d.kind.or_else(|| connected().map(|m| m.info.kind)).unwrap_or(DeviceKind::Mouse)
}

/// What the chosen rule gets from the rules above it.
pub fn settings_from_above(a: &App) -> Rule {
    let config = a.config();
    let i = a.interface.selected();
    config.rules.get(i).map(|r| above(&config, i, kind_of(a, r)).settings).unwrap_or_default()
}

type Update = Box<dyn Fn(&Cx<'_>)>;

type Get<T> = dyn Fn(&Rule) -> Option<T>;
type Set<T> = dyn Fn(&mut Rule, Option<T>);

/// Reads and writes one optional setting.
pub struct Field<T> {
    get: Rc<Get<T>>,
    set: Rc<Set<T>>,
}

impl<T> Clone for Field<T> {
    fn clone(&self) -> Self {
        Self { get: self.get.clone(), set: self.set.clone() }
    }
}

impl<T: 'static> Field<T> {
    pub fn new(
        get: impl Fn(&Rule) -> Option<T> + 'static,
        set: impl Fn(&mut Rule, Option<T>) + 'static,
    ) -> Self {
        Self { get: Rc::new(get), set: Rc::new(set) }
    }

    pub fn get(&self, r: &Rule) -> Option<T> {
        (self.get)(r)
    }

    pub fn write(&self, r: &mut Rule, v: Option<T>) {
        (self.set)(r, v);
    }

    /// Stores a value in the selected rule.
    pub fn store(&self, v: Option<T>) {
        edit_rule(|r| (self.set)(r, v));
    }
}

/// `field!(pointer.speed)` or, for a group that may be missing, `field!(buttons.auto_scroll?.speed)`.
macro_rules! field {
    ($a:ident . $b:ident) => {
        $crate::ui::bind::Field::new(|r| r.$a.$b.clone(), |r, v| r.$a.$b = v)
    };
    ($a:ident . $b:ident ? . $c:ident) => {
        $crate::ui::bind::Field::new(
            |r| r.$a.$b.as_ref().and_then(|x| x.$c.clone()),
            |r, v| r.$a.$b.get_or_insert_default().$c = v,
        )
    };
}
pub(crate) use field;

pub fn edit_rule(f: impl FnOnce(&mut Rule)) {
    with(|a| {
        let i = a.interface.selected();
        a.edit(|c| {
            if let Some(r) = c.rules.get_mut(i) {
                f(r);
            }
        });
    });
}

/// The same, with what the rule gets from above.
pub fn edit_rule_over(f: impl FnOnce(&mut Rule, &Rule)) {
    let above = with(settings_from_above).unwrap_or_default();
    edit_rule(|r| f(r, &above));
}

/// How a slider maps its position to a value.
#[derive(Clone, Copy)]
pub enum Scale {
    Linear,
    /// Equal steps multiply the value. For factors such as a speed.
    Factor,
    /// More room for small values, down to 0.
    Fine,
}

/// A number with its limits and its text.
#[derive(Clone, Copy)]
pub struct Range {
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub scale: Scale,
    pub unit: &'static str,
    pub decimals: usize,
}

impl Range {
    pub const fn new(min: f64, max: f64, default: f64, unit: &'static str, decimals: usize) -> Self {
        Self { min, max, default, scale: Scale::Linear, unit, decimals }
    }

    /// From 0, with fine steps near 0.
    pub const fn fine(max: f64, default: f64) -> Self {
        Self { min: 0.0, max, default, scale: Scale::Fine, unit: "", decimals: 2 }
    }

    pub const fn factor(min: f64, max: f64) -> Self {
        Self { min, max, default: 1.0, scale: Scale::Factor, unit: "×", decimals: 2 }
    }

    fn position_of(self, v: f64) -> f64 {
        match self.scale {
            Scale::Linear => v,
            Scale::Factor => v.max(1e-6).ln(),
            Scale::Fine => v.max(0.0).sqrt(),
        }
    }

    fn value_at(self, s: f64) -> f64 {
        let v = match self.scale {
            Scale::Linear => s,
            Scale::Factor => s.exp(),
            Scale::Fine => s * s,
        };
        self.round(v)
    }

    pub fn round(self, v: f64) -> f64 {
        let p = 10_f64.powi(self.decimals as i32);
        ((v * p).round() / p).clamp(self.min, self.max)
    }

    pub fn text(self, v: f64) -> String {
        let n = number(v, self.decimals);
        let n =
            if n.contains(['.', ',']) { n.trim_end_matches('0').trim_end_matches(['.', ',']) } else { &n };
        if self.unit.is_empty() || self.unit == "×" {
            format!("{n}{}", self.unit)
        } else {
            format!("{n} {}", self.unit)
        }
    }

    /// Accepts a number with or without the unit, and a comma as the decimal separator.
    pub fn parse(self, s: &str) -> Option<f64> {
        let s: String = s.trim().chars().take_while(|c| c.is_ascii_digit() || ".,-".contains(*c)).collect();
        s.replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| self.round(v))
    }
}

/// Collects the parts of a page.
#[derive(Default)]
pub struct Builder {
    updates: RefCell<Vec<Update>>,
    /// Views whose controls change the config file.
    editing: RefCell<Vec<View>>,
}

/// Runs whenever settings or state change.
pub struct Updates {
    all: Vec<Update>,
    editing: Vec<View>,
    locked: Cell<bool>,
}

impl Updates {
    /// With `locked`, the config file has a mistake and must not be written. The banner says so, and the controls are off.
    pub fn run(&self, cx: &Cx<'_>, locked: bool) {
        if self.locked.replace(locked) && !locked {
            self.editing.iter().for_each(|v| v.set_all_enabled(true));
        }
        self.all.iter().for_each(|u| u(cx));
        if locked {
            self.editing.iter().for_each(|v| v.set_all_enabled(false));
        }
    }
}

impl Builder {
    pub fn finish(self) -> Updates {
        Updates {
            all: self.updates.into_inner(),
            editing: self.editing.into_inner(),
            locked: Cell::new(false),
        }
    }

    /// Marks a view whose controls change the config file.
    pub fn edits(&self, v: View) -> View {
        self.editing.borrow_mut().push(v.clone());
        v
    }

    pub fn on_update(&self, f: impl Fn(&Cx<'_>) + 'static) {
        self.updates.borrow_mut().push(Box::new(f));
    }

    /// The button that takes a setting out of the rule.
    pub fn reset<T: 'static>(&self, name: &str, f: &Field<T>) -> View {
        let g = f.clone();
        let name = tf!("Take “{}” out of this rule", name);
        let b = Button::symbol("arrow.counterclockwise", &name, move || g.store(None)).quiet();
        let (v, f) = (b.view(), f.clone());
        self.on_update(move |cx| v.set_hidden(f.get(&cx.own).is_none()));
        b.view()
    }

    /// Says which rule above a value comes from.
    pub fn from<T: 'static>(&self, f: &Field<T>) -> Label {
        let l = Label::new("", Style::Note);
        let (l2, f) = (l.clone(), f.clone());
        self.on_update(move |cx| {
            let from = cx.source(&f);
            l2.view().set_hidden(from.is_none());
            l2.set(&tf!("From “{}”", from.unwrap_or_default()));
        });
        l
    }

    /// A row whose controls set one field.
    pub fn setting<T: 'static>(
        &self,
        title: &str,
        note: &str,
        mut controls: Vec<View>,
        f: &Field<T>,
    ) -> View {
        controls.insert(0, self.reset(title, f));
        line_from(title, note, &self.from(f), row(8.0, Align::Center, controls))
    }

    pub fn toggle(&self, title: &str, note: &str, default: bool, f: &Field<bool>) -> View {
        let g = f.clone();
        let c = Switch::new(title, move |on| g.store(Some(on)));
        let (c2, g) = (c.clone(), f.clone());
        self.on_update(move |cx| c2.set(cx.get(&g).unwrap_or(default)));
        self.setting(title, note, vec![c.into()], f)
    }

    pub fn slider(&self, title: &str, note: &str, r: Range, f: &Field<f64>) -> View {
        self.setting(title, note, vec![self.number(title, r, f)], f)
    }

    /// A slider with a text field for exact values.
    pub fn number(&self, name: &str, r: Range, f: &Field<f64>) -> View {
        self.number_or(name, r, f, |_| None)
    }

    /// The same, with the value to show while no rule sets it.
    pub fn number_or(
        &self,
        name: &str,
        r: Range,
        f: &Field<f64>,
        open: impl Fn(&App) -> Option<f64> + 'static,
    ) -> View {
        let g = f.clone();
        let s = Slider::new(name, r.position_of(r.min), r.position_of(r.max), move |v| {
            g.store(Some(r.value_at(v)));
        });
        let g = f.clone();
        let field = TextField::new(&tf!("{}, exact value", name), "", move |text| {
            match r.parse(text) {
                Some(v) => g.store(Some(v)),
                // Shows the old value again.
                None => act(App::refresh),
            }
        });
        let (s2, t2, g) = (s.clone(), field.clone(), f.clone());
        self.on_update(move |cx| {
            let v = cx.get(&g).or_else(|| open(cx.app)).unwrap_or(r.default);
            s2.set(r.position_of(v));
            s2.set_spoken(&r.text(v));
            t2.set(&r.text(v));
        });
        row(8.0, Align::Center, vec![s.view(), field.view().width(72.0)])
    }

    pub fn choice<T: Clone + PartialEq + 'static>(
        &self,
        title: &str,
        note: &str,
        options: Vec<(&'static str, T)>,
        default: T,
        f: &Field<T>,
    ) -> View {
        let titles: Vec<&str> = options.iter().map(|o| t(o.0)).collect();
        let values: Rc<Vec<T>> = Rc::new(options.into_iter().map(|o| o.1).collect());
        let (g, v) = (f.clone(), values.clone());
        let p = Popup::new(title, &titles, move |i| g.store(v.get(i).cloned()));
        let (p2, g) = (p.clone(), f.clone());
        self.on_update(move |cx| {
            let now = cx.get(&g).unwrap_or_else(|| default.clone());
            p2.select(values.iter().position(|v| *v == now).unwrap_or(0));
        });
        self.setting(title, note, vec![p.into()], f)
    }
}

impl Builder {
    /// Like [`fold`], and open at first for every rule where `used` finds something.
    pub fn fold(
        &self,
        title: &str,
        note: &str,
        used: impl Fn(&Rule) -> bool + 'static,
        rows: Vec<View>,
    ) -> Vec<View> {
        let (out, show) = folding(title, note, rows);
        let shown: Cell<Option<usize>> = Cell::new(None);
        self.on_update(move |cx| {
            if shown.replace(Some(cx.selected)) != Some(cx.selected) {
                show(used(&cx.all));
            }
        });
        out
    }
}

/// A row that shows and hides the rows below it. Rare settings stay out of the way like this.
pub fn fold(title: &str, note: &str, open: bool, rows: Vec<View>) -> Vec<View> {
    let (out, show) = folding(title, note, rows);
    show(open);
    out
}

fn folding(title: &str, note: &str, rows: Vec<View>) -> (Vec<View>, impl Fn(bool) + 'static + use<>) {
    let all = rows.clone();
    let hide = move |open: bool| all.iter().for_each(|r| r.set_hidden(!open));
    let hide2 = hide.clone();
    let b = Disclosure::new(title, hide);
    let mut out = vec![line(title, note, Some(b.view()))];
    out.extend(rows);
    (out, move |open| {
        b.set(open);
        hide2(open);
    })
}

pub fn rule_title(i: usize, r: &Rule) -> String {
    let name = match r.name.as_str() {
        "" => tf!("Rule {}", i + 1),
        // The name of the first rule comes from mou, so it follows the language.
        "All mice" => t("All mice").into(),
        n => n.into(),
    };
    if r.enabled { name } else { tf!("{} (off)", name) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_shown_and_read() {
        let r = Range::new(0.0, 500.0, 0.0, "ms", 1);
        assert_eq!((r.text(35.0), r.text(2.5)), ("35 ms".into(), "2.5 ms".into()));
        assert_eq!(r.parse("40 ms"), Some(40.0));
        assert_eq!(r.parse(" 2,54"), Some(2.5));
        assert_eq!(r.parse("9999"), Some(500.0));
        assert_eq!(r.parse("fast"), None);
        let f = Range::factor(0.1, 10.0);
        assert_eq!(f.text(1.0), "1×");
        assert_eq!(f.value_at(f.position_of(2.5)), 2.5);
        assert_eq!(Range::new(0.0, 1000.0, 0.0, "", 0).text(100.0), "100");
    }
}
