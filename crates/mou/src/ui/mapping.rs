//! The window that edits one mapping.

use super::action::{ActionPicker, all_buttons, button_title, direction_title};
use super::bind::fold;
use crate::app::{App, Status, act, with};
use crate::threads::events::Message;
use mou_core::config::{Config, DragMode, Mapping, Rule, When};
use mou_core::text::t;
use mou_core::tf;
use mou_core::trigger::{Input, Trigger};
use mou_core::types::{Button, Dir, Mods};
use mou_sys::ui::{
    Align, Button as Push, Checkbox, Ink, Label, Popup, Style, Switch, Symbol, View, Window, card, line,
    padded, row, scroller, section, sections, spacer,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What the user presses or turns.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Main {
    Button(Button),
    Wheel(Dir),
}

/// Positions in `Pickers`.
const SWIPES: std::ops::Range<usize> = 3..7;
const PRESS: usize = 7;
const WHEEL: usize = 8;

type Pickers = Vec<(&'static str, Rc<ActionPicker>)>;

pub struct Editor {
    window: Window,
    rule: usize,
    /// Position in the rule, if this is not a new mapping.
    index: Option<usize>,
    /// The rule when the window opened. The file can change meanwhile, and then the positions may mean something else.
    before: Option<Rule>,
    mods: Vec<(Mods, Checkbox)>,
    hold: [Popup; 2],
    main: Popup,
    also: [Popup; 2],
    buttons: Vec<Button>,
    mains: Vec<Main>,
    repeat: Switch,
    drag: Switch,
    pickers: Pickers,
    /// Rows that only make sense for buttons, and for the wheel.
    for_buttons: View,
    for_wheel: View,
    message: Label,
    sign: Symbol,
    record: Push,
    recording: Cell<bool>,
    /// A recorded trigger with more buttons than there are popups.
    exact: RefCell<Option<Trigger>>,
}

fn action_names() -> [&'static str; WHEEL] {
    [
        t("Short press"),
        t("Double press"),
        t("Long press"),
        t("Swipe up"),
        t("Swipe down"),
        t("Swipe left"),
        t("Swipe right"),
        t("While pressed"),
    ]
}

/// What to edit: a mapping of the rule, or a new one for a trigger.
#[derive(Clone)]
pub enum Edit {
    Existing(usize),
    New(Trigger),
    /// A new mapping that starts as this one, which belongs to a rule above.
    Copy(Box<Mapping>),
}

impl Editor {
    pub fn new(app: &App, rule: usize, what: &Edit) -> Self {
        let index = match what {
            Edit::Existing(i) => Some(*i),
            Edit::New(_) | Edit::Copy(_) => None,
        };
        let before = app.config().rules.get(rule).cloned();
        let mapping = index
            .and_then(|i| before.as_ref()?.buttons.map.as_ref()?.0.get(i).cloned())
            .unwrap_or_else(|| match what {
                Edit::New(t) => Mapping::new(t.clone()),
                Edit::Copy(m) => (**m).clone(),
                Edit::Existing(_) => Mapping::new(Trigger::button(Button::BACK)),
            });
        let mut buttons = all_buttons(true);
        // A special button of a mouse that is not connected now.
        for b in mapping.trigger.buttons().iter().chain(&mapping.trigger.hold) {
            if !buttons.contains(b) {
                buttons.push(*b);
            }
        }
        let mut mains: Vec<Main> = buttons.iter().map(|b| Main::Button(*b)).collect();
        mains.extend(Dir::ALL.map(Main::Wheel));
        let main_titles: Vec<String> = mains
            .iter()
            .map(|m| match m {
                Main::Button(b) => button_title(*b),
                Main::Wheel(d) => tf!("Wheel {}", direction_title(*d)),
            })
            .collect();
        let mut optional = vec![t("hold|Nothing").to_string()];
        optional.extend(buttons.iter().map(|b| button_title(*b)));

        // Any change ends the use of a recorded trigger and shows problems at once.
        let changed = || {
            with(|a| {
                let e = a.interface.editor.borrow().clone();
                if let Some(e) = e {
                    e.exact.replace(None);
                    e.update();
                }
            });
        };
        let popup = |name: &str, items: &[String]| Popup::new(name, items, move |_| changed());
        let mods = [
            (Mods::CTRL, "⌃ Control"),
            (Mods::OPTION, "⌥ Option"),
            (Mods::SHIFT, "⇧ Shift"),
            (Mods::CMD, "⌘ Command"),
        ]
        .map(|(m, n)| (m, Checkbox::new(n, move |_| changed())));
        let hold = [popup(t("Button to hold"), &optional), popup(t("Second button to hold"), &optional)];
        let main = popup(t("Button or wheel"), &main_titles);
        let also = [popup(t("Pressed together with"), &optional), popup(t("And with"), &optional)];
        let actions_changed = || {
            with(|a| {
                let e = a.interface.editor.borrow().clone();
                if let Some(e) = e {
                    e.update();
                }
            });
        };
        let mut pickers: Pickers =
            action_names().iter().map(|n| (*n, ActionPicker::new(n, actions_changed))).collect();
        pickers.push((t("Each notch"), ActionPicker::new(t("the wheel"), actions_changed)));
        let repeat = Switch::new(t("Repeat while the button is held"), move |_| actions_changed());

        let drag = Switch::new(t("Move through Spaces with the hand"), move |_| actions_changed());

        let picker_row = |i: usize| line(pickers[i].0, "", Some(pickers[i].1.view()));
        let m = &mapping;
        let mut gestures = vec![picker_row(0), picker_row(1), picker_row(2)];
        gestures.extend(fold(
            t("Swipes"),
            t("Hold the button and move the mouse."),
            m.has_swipe() || m.drag.is_some(),
            std::iter::once(line(
                t("Move through Spaces with the hand"),
                t("Sideways to the next Space, up for Mission Control, down for the windows of the app. Replaces the four swipes."),
                Some(drag.view()),
            ))
            .chain(SWIPES.map(picker_row))
            .collect(),
        ));
        gestures.extend(fold(
            t("Act at once"),
            t("Starts when you press and lasts until you let go, for example to hold a key. Replaces the presses and swipes above."),
            m.press.is_some(),
            vec![picker_row(PRESS), line(t("Repeat while the button is held"), "", Some(repeat.view()))],
        ));
        let for_buttons = section(t("What mou does"), "", card(gestures));
        let for_wheel = section(t("What mou does"), "", card(vec![picker_row(WHEEL)]));

        let record = Push::new(t("Record with the Mouse"), || {
            with(|a| {
                let e = a.interface.editor.borrow().clone();
                if let Some(e) = e {
                    e.toggle_recording(a);
                }
            });
        });
        let together = |p: &[Popup; 2]| row(6.0, Align::Center, vec![p[0].view(), p[1].view()]);
        let mut trigger = vec![
            line(t("Button or wheel"), "", Some(row(8.0, Align::Center, vec![record.view(), main.view()]))),
            line(
                t("Modifier keys"),
                "",
                Some(row(10.0, Align::Center, mods.iter().map(|m| m.1.view()).collect())),
            ),
        ];
        let combined = !m.trigger.hold.is_empty() || m.trigger.buttons().len() > 1;
        trigger.extend(fold(
            t("With other buttons"),
            "",
            combined,
            vec![
                line(t("Pressed together with"), "", Some(together(&also))),
                line(t("While holding"), "", Some(together(&hold))),
            ],
        ));
        let message = Label::new("", Style::Note);
        let sign = Symbol::new("exclamationmark.triangle", 15.0);
        sign.tint(Ink::Warning);
        let remove = Push::new(t("Remove"), || {
            with(|a| {
                let e = a.interface.editor.borrow().clone();
                if let Some(e) = e {
                    e.remove(a);
                }
            });
        });
        remove.view().set_hidden(index.is_none());
        let footer = row(
            8.0,
            Align::Center,
            vec![
                remove.view(),
                sign.view(),
                message.view(),
                spacer(),
                Push::new(t("Cancel"), || act(|a| a.interface.close_editor())).cancel().into(),
                Push::new(t("Save"), || {
                    with(|a| {
                        let e = a.interface.editor.borrow().clone();
                        if let Some(e) = e {
                            e.save(a);
                        }
                    });
                })
                .default()
                .into(),
            ],
        );
        let content = sections(
            20.0,
            vec![
                Label::new(if index.is_some() { t("Edit Mapping") } else { t("New Mapping") }, Style::Title)
                    .into(),
                section(t("When you use"), "", card(trigger)),
                for_buttons.clone(),
                for_wheel.clone(),
            ],
        );
        let window = Window::new(t("Mapping"), (550.0, 580.0), true);
        window.set_content(&sections(
            0.0,
            vec![scroller(content).min_height(300.0), padded(footer, 24.0, 14.0)],
        ));
        window.on_close(|| act(|a| a.events.send(Message::Capture(false))));

        let e = Self {
            window,
            rule,
            index,
            before,
            mods: mods.into(),
            hold,
            main,
            also,
            buttons,
            mains,
            repeat,
            drag,
            pickers,
            for_buttons,
            for_wheel,
            message,
            sign,
            record,
            recording: Cell::new(false),
            exact: RefCell::new(None),
        };
        e.set_trigger(&mapping.trigger);
        let m = &mapping;
        let actions = [
            &m.click,
            &m.double,
            &m.long,
            &m.swipe_up,
            &m.swipe_down,
            &m.swipe_left,
            &m.swipe_right,
            &m.press,
            &m.action,
        ];
        for ((_, p), a) in e.pickers.iter().zip(actions) {
            p.set(a.as_ref());
        }
        e.repeat.set(m.repeat);
        e.drag.set(m.drag.is_some());
        e.update();
        e
    }

    #[cfg(debug_assertions)]
    pub fn window(&self) -> &Window {
        &self.window
    }

    pub fn show(&self, parent: &Window) {
        self.window.show_in(parent);
    }

    pub fn close(&self) {
        if self.window.is_visible() {
            self.window.close();
        }
    }

    fn set_trigger(&self, t: &Trigger) {
        self.mods.iter().for_each(|(m, c)| c.set(t.mods.has(*m)));
        let choose = |p: &Popup, b: Option<&Button>| {
            p.select(b.and_then(|b| self.buttons.iter().position(|x| x == b)).map_or(0, |i| i + 1));
        };
        self.hold.iter().enumerate().for_each(|(i, p)| choose(p, t.hold.get(i)));
        let main = match &t.input {
            Input::Buttons(b) => Main::Button(b.first().copied().unwrap_or(Button::BACK)),
            Input::Wheel(d) => Main::Wheel(*d),
        };
        self.main.select(self.mains.iter().position(|m| *m == main).unwrap_or(0));
        self.also.iter().enumerate().for_each(|(i, p)| choose(p, t.buttons().get(i + 1)));
        self.exact.replace(Some(t.clone()));
    }

    fn trigger(&self) -> Result<Trigger, String> {
        if let Some(t) = &*self.exact.borrow() {
            return Ok(t.clone());
        }
        let read = |p: &Popup| p.selected().checked_sub(1).and_then(|i| self.buttons.get(i).copied());
        let list = |p: &[Popup; 2]| {
            let mut v: Vec<Button> = p.iter().filter_map(read).collect();
            v.sort();
            v.dedup();
            v
        };
        let input = match self.mains.get(self.main.selected()) {
            Some(Main::Wheel(d)) => Input::Wheel(*d),
            Some(Main::Button(b)) => {
                let mut v = list(&self.also);
                v.push(*b);
                v.sort();
                v.dedup();
                Input::Buttons(v)
            }
            None => return Err(t("Choose a button or a wheel direction.").into()),
        };
        let mods = self.mods.iter().filter(|m| m.1.is_on()).fold(Mods::NONE, |a, m| a.with(m.0));
        Ok(Trigger { mods, hold: list(&self.hold), input })
    }

    fn mapping(&self) -> Result<Mapping, String> {
        let mut m = Mapping::new(self.trigger()?);
        if matches!(m.trigger.input, Input::Wheel(_)) {
            m.action = self.pickers[WHEEL].1.get()?;
        } else {
            let get = |i: usize| self.pickers[i].1.get().map_err(|e| format!("{}: {e}", self.pickers[i].0));
            m.click = get(0)?;
            m.double = get(1)?;
            m.long = get(2)?;
            if self.drag.is_on() {
                m.drag = Some(DragMode::Spaces);
            } else {
                m.swipe_up = get(3)?;
                m.swipe_down = get(4)?;
                m.swipe_left = get(5)?;
                m.swipe_right = get(6)?;
            }
            m.press = get(PRESS)?;
            m.repeat = self.repeat.is_on() && m.press.is_some();
        }
        // The messages quote the text form, which this window does not show.
        m.check().map_err(|e| explain(&m, &e))?;
        Ok(m)
    }

    fn update(&self) {
        let wheel = matches!(self.mains.get(self.main.selected()), Some(Main::Wheel(_)));
        self.for_buttons.set_hidden(wheel);
        self.for_wheel.set_hidden(!wheel);
        self.also.iter().for_each(|p| p.set_enabled(!wheel));
        for i in SWIPES {
            self.pickers[i].1.set_enabled(!self.drag.is_on());
        }
        self.warn(&self.mapping().err().unwrap_or_default());
    }

    /// Says what is still wrong. An empty text means that everything fits.
    fn warn(&self, text: &str) {
        self.sign.view().set_hidden(text.is_empty());
        self.message.set(text);
    }

    fn toggle_recording(&self, app: &App) {
        if app.status() != Status::Active {
            return self.warn(t("Recording needs mou to be on. Choose the button from the list instead."));
        }
        let on = !self.recording.get();
        self.recording.set(on);
        app.events.send(Message::Capture(on));
        self.record.set_title(if on { t("Stop Recording") } else { t("Record with the Mouse") });
        if on {
            self.sign.view().set_hidden(true);
            self.message.set(t("Press a button, or hold one and turn the wheel. Modifier keys count too."));
        } else {
            self.update();
        }
    }

    /// Recording ends when mou does, because nothing would arrive any more.
    pub fn refresh(&self, app: &App) {
        if self.recording.get() && app.status() != Status::Active {
            self.toggle_off();
            self.warn(t("Recording needs mou to be on. Choose the button from the list instead."));
        }
    }

    fn toggle_off(&self) {
        self.recording.set(false);
        self.record.set_title(t("Record with the Mouse"));
    }

    pub fn captured(&self, trigger: &Trigger) {
        self.toggle_off();
        self.set_trigger(trigger);
        self.update();
    }

    /// Whether the rule is still the one that was opened. Says so if not.
    fn is_current(&self, app: &App) -> bool {
        let same = app.config().rules.get(self.rule) == self.before.as_ref();
        if !same {
            self.warn(t("The rule has changed meanwhile. Close this window and open the mapping again."));
        }
        same
    }

    fn remove(&self, app: &App) {
        let Some(i) = self.index.filter(|_| self.is_current(app)) else { return };
        app.edit(|c| {
            let map = c.rules.get_mut(self.rule).and_then(|r| r.buttons.map.as_mut());
            if let Some(m) = map.filter(|m| i < m.0.len()) {
                m.0.remove(i);
            }
        });
        app.interface.close_editor();
    }

    fn save(&self, app: &App) {
        self.window.finish_editing();
        let m = match self.mapping() {
            Ok(m) => m,
            Err(e) => return self.warn(&e),
        };
        let twice = app.config().rules.get(self.rule).is_some_and(|r: &Rule| {
            let map = r.buttons.map.iter().flat_map(|m| &m.0).enumerate();
            map.into_iter().any(|(i, o)| Some(i) != self.index && o.trigger == m.trigger)
        });
        if twice {
            return self.warn(t("This rule already has a mapping for that."));
        }
        if !self.is_current(app) {
            return;
        }
        app.edit(|c| save_mapping(c, self.rule, self.index, m));
        app.interface.close_editor();
    }
}

fn save_mapping(c: &mut Config, rule: usize, index: Option<usize>, m: Mapping) {
    // The user can remove the last rule. Create a mouse rule only on Save.
    if rule == 0 && index.is_none() && c.rules.is_empty() {
        c.rules.push(Rule { name: t("All mice").into(), when: When::mice(), ..Default::default() });
    }
    let Some(r) = c.rules.get_mut(rule) else { return };
    let map = &mut r.buttons.map.get_or_insert_default().0;
    match index.and_then(|i| map.get_mut(i)) {
        Some(old) => *old = m,
        None => map.push(m),
    }
}

fn explain(m: &Mapping, e: &str) -> String {
    let gestures = m.has_gesture();
    if m.press.is_some() && gestures {
        t("“While pressed” acts at once, so it cannot be combined with presses and swipes.").into()
    } else if m.press.is_none() && !gestures && m.action.is_none() {
        t("Choose at least one action.").into()
    } else if m.double.is_some() && m.trigger.buttons().len() > 1 {
        t("A double press works with one button, not with several.").into()
    } else {
        e.replace('`', "“")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mou_core::action::Action;

    #[test]
    fn the_first_mapping_after_removing_all_rules_applies_only_to_mice() {
        let mut c = Config::default();
        let mut m = Mapping::new(Trigger::button(Button::MIDDLE));
        m.click = Some(Action::Button(Button::FORWARD));
        save_mapping(&mut c, 0, None, m.clone());
        assert_eq!(c.rules.len(), 1);
        assert_eq!(c.rules[0].when, When::mice());
        assert_eq!(c.rules[0].buttons.back_forward, None);
        assert_eq!(c.rules[0].buttons.map.as_ref().unwrap().0, [m.clone()]);
        m.click = Some(Action::Button(Button::BACK));
        save_mapping(&mut c, 0, Some(0), m.clone());
        assert_eq!(c.rules[0].buttons.map.as_ref().unwrap().0, [m]);
    }
}
