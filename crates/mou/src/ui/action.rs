//! Choosing what a trigger does, and which button is meant.

use crate::app::with;
use mou_core::action::{Action, Command, Distance};
use mou_core::text::{Lang, lang, t};
use mou_core::tf;
use mou_core::trigger::{Input, Trigger};
use mou_core::types::{Button, Dir, Mods};
use mou_sys::ui::{Align, Button as Push, Checkbox, Popup, Recorder, TextField, View, row};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Unset,
    Default,
    Nothing,
    Command(Command),
    Keys,
    Button,
    DoubleClick,
    Scroll,
    Run,
    Open,
    Profile,
    Separator,
}

fn kinds() -> Vec<(Kind, String)> {
    let mut out = vec![
        (Kind::Unset, t("Not used").to_string()),
        (Kind::Separator, String::new()),
        (Kind::Keys, t("Keyboard shortcut").into()),
        (Kind::Button, t("Mouse button").into()),
        (Kind::DoubleClick, t("Double click").into()),
        (Kind::Scroll, t("action|Scroll").into()),
        (Kind::Open, t("Open an app or file").into()),
        (Kind::Run, t("Shell command").into()),
        (Kind::Profile, t("Switch to profile").into()),
    ];
    let mut group = "";
    for c in Command::ALL {
        if c.group() != group {
            group = c.group();
            out.push((Kind::Separator, format!("#{}", t(group))));
        }
        out.push((Kind::Command(*c), t(c.title()).into()));
    }
    out.push((Kind::Separator, String::new()));
    out.push((Kind::Nothing, t("Do nothing").into()));
    out.push((Kind::Default, t("As without mou").into()));
    out
}

const fn kind_of(a: Option<&Action>) -> Kind {
    match a {
        None => Kind::Unset,
        Some(Action::Default) => Kind::Default,
        Some(Action::Nothing) => Kind::Nothing,
        Some(Action::Command(c)) => Kind::Command(*c),
        Some(Action::Keys(_)) => Kind::Keys,
        Some(Action::Button(_)) => Kind::Button,
        Some(Action::DoubleClick) => Kind::DoubleClick,
        Some(Action::Scroll(..)) => Kind::Scroll,
        Some(Action::Run(_)) => Kind::Run,
        Some(Action::Open(_)) => Kind::Open,
        Some(Action::Profile(_)) => Kind::Profile,
    }
}

pub fn button_title(b: Button) -> String {
    match b {
        Button::LEFT => t("Left button").into(),
        Button::RIGHT => t("Right button").into(),
        Button::MIDDLE => t("Middle button").into(),
        Button::BACK => t("Back button").into(),
        Button::FORWARD => t("Forward button").into(),
        b => match b.control() {
            Some(c) => mou_core::hidpp::control_name(c)
                .map_or_else(|| tf!("Special control {}", format!("0x{c:04x}")), |n| t(n).to_string()),
            None => tf!("Button {}", b.0 + 1),
        },
    }
}

/// Buttons a user may want to choose, with the special ones of connected devices.
pub fn all_buttons(special: bool) -> Vec<Button> {
    let mut out: Vec<Button> = (0..32).map(Button).collect();
    if special {
        out.extend(
            with(|a| a.hardware.borrow().iter().flat_map(|h| h.buttons.clone()).collect::<Vec<_>>())
                .unwrap_or_default()
                .into_iter()
                .map(|b| b.0),
        );
    }
    out
}

pub fn direction_title(d: Dir) -> &'static str {
    match d {
        Dir::Up => t("dir|up"),
        Dir::Down => t("dir|down"),
        Dir::Left => t("dir|left"),
        Dir::Right => t("dir|right"),
    }
}

fn distance_title(d: Distance) -> String {
    let n = |v: f64| mou_core::text::number(v, if v.fract() == 0.0 { 0 } else { 1 });
    match d {
        Distance::System => String::new(),
        Distance::Lines(l) => tf!("{} lines", n(l)),
        Distance::Pixels(p) => tf!("{} px", n(p)),
    }
}

/// `Safari` for `/Applications/Safari.app`. Addresses stay as they are.
fn open_name(p: &str) -> &str {
    if p.contains("://") {
        return p;
    }
    let name = p.trim_end_matches('/').rsplit('/').next().unwrap_or(p);
    name.strip_suffix(".app").unwrap_or(name)
}

/// What an action does, for lists.
pub fn action_title(a: &Action) -> String {
    match a {
        Action::Default => t("As without mou").into(),
        Action::Nothing => t("Do nothing").into(),
        Action::Command(c) => t(c.title()).into(),
        Action::Keys(k) => mou_sys::ui::pretty(k),
        Action::Button(b) => button_title(*b),
        Action::DoubleClick => t("Double click").into(),
        Action::Scroll(d, Distance::System) => tf!("Scroll {}", direction_title(*d)),
        Action::Scroll(d, n) => tf!("Scroll {} by {}", direction_title(*d), distance_title(*n)),
        Action::Run(c) => tf!("Run “{}”", c),
        Action::Open(p) => tf!("Open {}", open_name(p)),
        Action::Profile(p) => tf!("Profile “{}”", p),
    }
}

/// `⌘ Back button`, `Left button + Right button`, `Wheel up while holding Back button`
pub fn trigger_title(t: &Trigger) -> String {
    let names = |b: &[Button]| b.iter().map(|b| button_title(*b)).collect::<Vec<_>>().join(" + ");
    let mut out = String::new();
    for (m, s) in SYMBOLS {
        if t.mods.has(m) {
            out.push_str(s);
        }
    }
    if !t.mods.is_empty() {
        out.push(' ');
    }
    out += &match &t.input {
        Input::Buttons(b) => names(b),
        Input::Wheel(d) => tf!("Wheel {}", direction_title(*d)),
    };
    if t.hold.is_empty() {
        out
    } else {
        {
            // In the middle of a sentence.
            let hold = names(&t.hold);
            let hold = if lang() == Lang::Vietnamese { hold.to_lowercase() } else { hold };
            tf!("{} while holding {}", out, hold)
        }
    }
}

const SYMBOLS: [(Mods, &str); 4] =
    [(Mods::CTRL, "⌃"), (Mods::OPTION, "⌥"), (Mods::SHIFT, "⇧"), (Mods::CMD, "⌘")];

/// A popup for the kind of action, followed by the control for its details.
pub struct ActionPicker {
    view: View,
    kinds: Vec<(Kind, String)>,
    popup: Popup,
    recorder: Recorder,
    button: Popup,
    direction: Popup,
    distance: TextField,
    command: TextField,
    /// Shows what will be opened, and lets the user choose something else.
    open: Push,
    profile: Popup,
    profiles: RefCell<Vec<String>>,
    kind: Cell<Kind>,
    action: RefCell<Option<Action>>,
    changed: Box<dyn Fn()>,
}

impl ActionPicker {
    pub fn new(name: &str, changed: impl Fn() + 'static) -> Rc<Self> {
        let kinds = kinds();
        let titles: Vec<String> = kinds.iter().map(|k| k.1.clone()).collect();
        let profiles = with(|a| a.config().profiles.iter().map(|p| p.name.clone()).collect::<Vec<_>>());
        let profiles = profiles.unwrap_or_default();
        let buttons: Vec<String> = all_buttons(false).into_iter().map(button_title).collect();
        Rc::new_cyclic(|me: &std::rc::Weak<Self>| {
            let on = |f: fn(&Self)| {
                let me = me.clone();
                move || {
                    if let Some(p) = me.upgrade() {
                        f(&p);
                    }
                }
            };
            let (a, b, c, d, e, g) = (
                on(Self::kind_chosen),
                on(Self::read_details),
                on(Self::read_details),
                on(Self::read_details),
                on(Self::read_details),
                on(Self::read_details),
            );
            let (me2, me3) = (me.clone(), me.clone());
            let mut p = Self {
                view: row(6.0, Align::Center, vec![]),
                popup: Popup::new(&tf!("Action for {}", name), &titles, move |_| a()),
                recorder: Recorder::new(&tf!("Shortcut for {}", name), move |c| {
                    if let Some(p) = me2.upgrade() {
                        p.recorder.set(Some(&c));
                        p.put(Some(Action::Keys(c)));
                    }
                }),
                button: Popup::new(&tf!("Mouse button for {}", name), &buttons, move |_| b()),
                direction: Popup::new(
                    &tf!("Scroll direction for {}", name),
                    &[t("Up"), t("Down"), t("Left"), t("Right")],
                    move |_| c(),
                ),
                distance: TextField::new(
                    &tf!("Scroll distance for {}", name),
                    t("3 lines or 40 px"),
                    move |_| d(),
                ),
                open: Push::new(t("Choose…"), move || {
                    if let Some(p) = me3.upgrade() {
                        p.choose_file();
                    }
                }),
                command: TextField::new(&tf!("Shell command for {}", name), "open -a Safari", move |_| e()),
                profile: Popup::new(&tf!("Profile for {}", name), &profiles, move |_| g()),
                profiles: RefCell::new(profiles),
                kinds,
                kind: Cell::new(Kind::Unset),
                action: RefCell::new(None),
                changed: Box::new(changed),
            };
            p.view = row(
                6.0,
                Align::Center,
                vec![
                    p.popup.view().width(180.0),
                    p.recorder.view(),
                    p.button.view(),
                    p.direction.view(),
                    p.distance.view().width(100.0),
                    p.command.view().width(160.0),
                    p.open.view().max_width(160.0),
                    p.profile.view(),
                ],
            );
            p
        })
    }

    pub fn view(&self) -> View {
        self.view.clone()
    }

    /// With its details: what cannot count cannot be changed either.
    pub fn set_enabled(&self, on: bool) {
        self.view.set_all_enabled(on);
    }

    fn show_details(&self) {
        let k = self.kind.get();
        self.recorder.view().set_hidden(k != Kind::Keys);
        self.button.view().set_hidden(k != Kind::Button);
        self.direction.view().set_hidden(k != Kind::Scroll);
        self.distance.view().set_hidden(k != Kind::Scroll);
        self.command.view().set_hidden(k != Kind::Run);
        self.open.view().set_hidden(k != Kind::Open);
        self.profile.view().set_hidden(k != Kind::Profile);
    }

    pub fn set(&self, a: Option<&Action>) {
        let k = kind_of(a);
        self.kind.set(k);
        self.action.replace(a.cloned());
        self.popup.select(self.kinds.iter().position(|x| x.0 == k).unwrap_or(0));
        match a {
            Some(Action::Keys(c)) => self.recorder.set(Some(c)),
            Some(Action::Button(b)) => self.button.select(b.0 as usize),
            Some(Action::Scroll(d, n)) => {
                self.direction.select(Dir::ALL.iter().position(|x| x == d).unwrap_or(0));
                self.distance.set(&n.to_string());
            }
            Some(Action::Run(c)) => self.command.set(c),
            Some(Action::Open(p)) => self.open.set_title(open_name(p)),
            Some(Action::Profile(p)) => {
                let mut names = self.profiles.borrow_mut();
                let at = names.iter().position(|x| **x == **p).unwrap_or_else(|| {
                    // The profile is gone. Showing another one would be a lie.
                    names.push(p.to_string());
                    let gone = |n: &String| **n == **p;
                    let titles =
                        names.iter().map(|n| if gone(n) { tf!("{} (missing)", n) } else { n.clone() });
                    self.profile.set_items(&titles.collect::<Vec<_>>());
                    names.len() - 1
                });
                self.profile.select(at);
            }
            _ => {}
        }
        self.show_details();
    }

    /// The chosen action, or what is missing.
    pub fn get(&self) -> Result<Option<Action>, String> {
        let k = self.kind.get();
        // The text may not have been committed yet.
        match k {
            Kind::Run => {
                let typed = self.command.text();
                if typed.trim().is_empty() {
                    Err(t("Enter a shell command.").into())
                } else {
                    format!("run {typed}").parse().map(Some)
                }
            }
            Kind::Scroll => {
                let dir = Dir::ALL[self.direction.selected().min(3)];
                let typed = self.distance.text();
                let n = if typed.trim().is_empty() { Distance::System } else { typed.parse()? };
                Ok(Some(Action::Scroll(dir, n)))
            }
            Kind::Keys => match &*self.action.borrow() {
                Some(a @ Action::Keys(_)) => Ok(Some(a.clone())),
                _ => Err(t("Record a keyboard shortcut.").into()),
            },
            Kind::Open => match &*self.action.borrow() {
                Some(a @ Action::Open(_)) => Ok(Some(a.clone())),
                _ => Err(t("Choose what to open.").into()),
            },
            Kind::Profile if self.profiles.borrow().is_empty() => {
                Err(t("There is no profile yet. Add one on the Rules page.").into())
            }
            _ => Ok(self.action.borrow().clone()),
        }
    }

    fn put(&self, a: Option<Action>) {
        self.action.replace(a);
        (self.changed)();
    }

    fn choose_file(&self) {
        let apps = std::path::Path::new("/Applications");
        let Some(p) = mou_sys::ui::choose_any(t("Choose an app, a file, or a folder."), Some(apps)) else {
            return;
        };
        let p = p.to_string_lossy();
        self.open.set_title(open_name(&p));
        self.put(Some(Action::Open(p.as_ref().into())));
    }

    fn kind_chosen(&self) {
        let k = self.kinds.get(self.popup.selected()).map_or(Kind::Unset, |k| k.0);
        self.kind.set(k);
        self.show_details();
        self.read_details();
        if k == Kind::Open && self.action.borrow().is_none() {
            self.open.set_title(t("Choose…"));
        }
    }

    fn read_details(&self) {
        let a = match self.kind.get() {
            Kind::Unset | Kind::Separator => None,
            Kind::Default => Some(Action::Default),
            Kind::Nothing => Some(Action::Nothing),
            Kind::Command(c) => Some(Action::Command(c)),
            Kind::DoubleClick => Some(Action::DoubleClick),
            Kind::Button => Some(Action::Button(Button(self.button.selected() as u32))),
            Kind::Profile => self
                .profiles
                .borrow()
                .get(self.profile.selected())
                .map(|p| Action::Profile(p.as_str().into())),
            Kind::Open => self.action.borrow().clone().filter(|a| matches!(a, Action::Open(_))),
            Kind::Keys => self.action.borrow().clone().filter(|a| matches!(a, Action::Keys(_))),
            Kind::Scroll | Kind::Run => self.get().ok().flatten(),
        };
        self.put(a);
    }
}

/// Four checkboxes for modifier keys and a popup for a button.
pub struct ButtonPicker {
    /// Made once, because a second row would take the controls out of the first.
    view: View,
    mods: Vec<(Mods, Checkbox)>,
    popup: Popup,
    buttons: RefCell<Vec<Button>>,
}

impl ButtonPicker {
    pub fn new(name: &str, changed: impl Fn(Trigger) + 'static) -> Rc<Self> {
        let changed = Rc::new(changed);
        Rc::new_cyclic(|me: &std::rc::Weak<Self>| {
            let tell = {
                let (me, changed) = (me.clone(), changed.clone());
                Rc::new(move || {
                    if let Some(p) = me.upgrade() {
                        changed(p.get());
                    }
                })
            };
            let mods = SYMBOLS.map(|(m, s)| {
                let t = tell.clone();
                (m, Checkbox::new(s, move |_| t()))
            });
            let popup = Popup::new::<&str>(name, &[], move |_| tell());
            let mut v: Vec<View> = mods
                .iter()
                .zip(["Control", "Option", "Shift", "Command"])
                .map(|((_, c), n)| c.view().described(n))
                .collect();
            v.push(popup.view());
            let view = row(6.0, Align::Center, v);
            Self { view, mods: mods.into(), popup, buttons: RefCell::default() }
        })
    }

    pub fn get(&self) -> Trigger {
        let mods = self.mods.iter().filter(|m| m.1.is_on()).fold(Mods::NONE, |a, m| a.with(m.0));
        let b = self.buttons.borrow().get(self.popup.selected()).copied().unwrap_or(Button::MIDDLE);
        Trigger { mods, ..Trigger::button(b) }
    }

    pub fn set(&self, t: &Trigger) {
        self.mods.iter().for_each(|(m, c)| c.set(t.mods.has(*m)));
        // The special buttons come and go with the devices, and a rule can name one of a mouse that is not there.
        let mut list = all_buttons(true);
        let b = t.buttons().first().copied().unwrap_or(Button::MIDDLE);
        if !list.contains(&b) {
            list.push(b);
        }
        if *self.buttons.borrow() != list {
            self.popup.set_items(&list.iter().map(|b| button_title(*b)).collect::<Vec<_>>());
            self.buttons.replace(list);
        }
        self.popup.select(self.buttons.borrow().iter().position(|x| *x == b).unwrap_or(0));
    }

    pub fn view(&self) -> View {
        self.view.clone()
    }
}
