//! Connects controls with fields of a rule. A control shows the value of the selected rule, or the default
//! if the rule leaves it open, and then has no reset button.

use crate::app::{App, act, with};
use mou_core::config::{Config, Rule};
use mou_core::text::{number, t};
use mou_core::tf;
use mou_sys::ui::{Align, Button, Popup, Slider, Switch, TextField, View, disclosure, line, row};
use std::cell::RefCell;
use std::rc::Rc;

/// What the controls are updated from.
pub struct Cx<'a> {
    pub app: &'a App,
    pub config: &'a Config,
    pub selected: usize,
}

impl Cx<'_> {
    pub fn rule(&self) -> Rule {
        self.config.rules.get(self.selected).cloned().unwrap_or_default()
    }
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
}

/// Runs whenever settings or state change.
pub struct Updates(Vec<Update>);

impl Updates {
    pub fn run(&self, cx: &Cx<'_>) {
        self.0.iter().for_each(|u| u(cx));
    }
}

impl Builder {
    pub fn finish(self) -> Updates {
        Updates(self.updates.into_inner())
    }

    pub fn on_update(&self, f: impl Fn(&Cx<'_>) + 'static) {
        self.updates.borrow_mut().push(Box::new(f));
    }

    /// The button that takes a setting out of the rule.
    fn reset<T: 'static>(&self, name: &str, f: &Field<T>) -> View {
        let g = f.clone();
        let name = tf!("Take “{}” out of this rule", name);
        let b = Button::symbol("arrow.uturn.backward", &name, move || g.store(None)).quiet();
        let (v, f) = (b.view(), f.clone());
        self.on_update(move |cx| v.set_hidden(f.get(&cx.rule()).is_none()));
        b.view()
    }

    /// A row whose control sets one field.
    fn setting<T: 'static>(&self, title: &str, note: &str, mut controls: Vec<View>, f: &Field<T>) -> View {
        controls.insert(0, self.reset(title, f));
        line(title, note, Some(row(8.0, Align::Center, controls)))
    }

    pub fn toggle(&self, title: &str, note: &str, default: bool, f: &Field<bool>) -> View {
        let g = f.clone();
        let c = Switch::new(title, move |on| g.store(Some(on)));
        let (c2, g) = (c.clone(), f.clone());
        self.on_update(move |cx| c2.set(g.get(&cx.rule()).unwrap_or(default)));
        self.setting(title, note, vec![c.into()], f)
    }

    pub fn slider(&self, title: &str, note: &str, r: Range, f: &Field<f64>) -> View {
        self.setting(title, note, vec![self.number(title, r, f)], f)
    }

    /// A slider with a text field for exact values.
    pub fn number(&self, name: &str, r: Range, f: &Field<f64>) -> View {
        self.number_or(name, r, f, |_| None)
    }

    /// The same, with the value to show while the rule leaves it open.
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
            let v = g.get(&cx.rule()).or_else(|| open(cx.app)).unwrap_or(r.default);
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
            let now = g.get(&cx.rule()).unwrap_or_else(|| default.clone());
            p2.select(values.iter().position(|v| *v == now).unwrap_or(0));
        });
        self.setting(title, note, vec![p.into()], f)
    }
}

/// A row that shows and hides the rows below it. Rare settings stay out of the way like this.
pub fn fold(title: &str, note: &str, open: bool, rows: Vec<View>) -> Vec<View> {
    rows.iter().for_each(|r| r.set_hidden(!open));
    let all = rows.clone();
    let b = disclosure(title, open, move |open| all.iter().for_each(|r| r.set_hidden(!open)));
    let mut out = vec![line(title, note, Some(b))];
    out.extend(rows);
    out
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
