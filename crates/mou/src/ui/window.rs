//! The main window: the pages in a sidebar, the switch for mou below them, and the rule being changed in the toolbar.

use super::banner::Banner;
use super::bind::{Cx, Updates, rule_title};
use super::{pages, scope, undo};
use crate::app::{App, Status, act, with};
use crate::threads::events::Message;
use mou_core::text::t;
use mou_core::tf;
use mou_core::types::SEC;
use mou_store::state;
use mou_sys::runloop::Timer;
use mou_sys::time;
use mou_sys::ui::{
    self, Align, Holder, Label, List, MenuButton, Place, Shell, Style, Switch, Tab, Tool, ToolKind, View,
    Window, row, scroller, sections, spacer,
};
use std::cell::{Cell, OnceCell, RefCell};

/// The pages by group, in the current language.
fn groups() -> Vec<(String, Vec<Tab>)> {
    let tab = |id, title: &str, symbol| Tab { id, title: title.into(), symbol };
    vec![
        (
            t("sidebar|Mouse").into(),
            vec![
                tab("scrolling", t("Scrolling"), "arrow.up.and.down.circle"),
                tab("pointer", t("Pointer"), "cursorarrow.motionlines"),
                tab("buttons", t("Buttons"), "computermouse"),
            ],
        ),
        (
            t("sidebar|Where It Applies").into(),
            vec![tab("rules", t("Rules"), "square.3.layers.3d"), tab("devices", t("Devices"), "magicmouse")],
        ),
        (
            "mou".into(),
            vec![
                tab("inspector", t("Inspector"), "waveform.path.ecg"),
                tab("history", t("History"), "clock.arrow.circlepath"),
            ],
        ),
    ]
}

pub const PAGES: [&str; 7] = ["scrolling", "pointer", "buttons", "rules", "devices", "inspector", "history"];

/// The titles of the pages in the same order, for the menu.
pub fn titles() -> Vec<String> {
    groups().into_iter().flat_map(|g| g.1).map(|t| t.title).collect()
}

/// The pages whose settings belong to a rule.
const OF_A_RULE: usize = 3;

/// A page and how it keeps up to date.
pub struct Page {
    pub view: View,
    pub updates: Updates,
}

/// The parts of the inspector that change all the time.
pub struct Live {
    pub list: List,
    pub numbers: pages::inspector::Numbers,
    pub paused: Cell<bool>,
    /// Only one of them is visible.
    pub stop: View,
    pub go_on: View,
}

/// A page that has been open, with the place for the banner above it.
struct Open {
    page: Page,
    view: View,
    banner: Holder,
    /// Only the inspector has one.
    live: Option<Live>,
}

impl Open {
    fn new(id: &str) -> Self {
        let (page, live) = match id {
            "pointer" => (pages::pointer::page(), None),
            "buttons" => (pages::buttons::page(), None),
            "rules" => (pages::rules::page(), None),
            "devices" => (pages::devices::page(), None),
            "history" => (pages::history::page(), None),
            "inspector" => {
                let (page, live) = pages::inspector::page();
                (page, Some(live))
            }
            _ => (pages::scrolling::page(), None),
        };
        let banner = Holder::default();
        let view = scroller(column_of(&banner, &page));
        Self { page, view, banner, live }
    }
}

/// The switch at the bottom of the sidebar.
struct Power {
    text: Label,
    switch: Switch,
}

pub struct Main {
    shell: Shell,
    tabs: Vec<Tab>,
    /// Made when they open for the first time, because each takes a moment and some memory. They keep their place
    /// when others are shown.
    pages: [OnceCell<Open>; PAGES.len()],
    current: Cell<usize>,
    banner: Banner,
    power: Power,
    rule: MenuButton,
    /// The width of the sidebar before the user has hidden it.
    sidebar: Cell<Option<f64>>,
    clock: Timer,
    /// The inspector compares CPU time over this period.
    last_cpu: RefCell<Option<(u64, u64)>>,
}

/// The beginning of a text, if it is longer than so many characters.
fn short(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.into();
    }
    let start: String = text.chars().take(most - 1).collect();
    format!("{}…", start.trim_end())
}

#[test]
fn a_long_name_is_cut() {
    assert_eq!(short("Safari", 6), "Safari");
    assert_eq!(short("Chuột ở nhà", 7), "Chuột…");
}

/// Pauses and resumes. Where that is not enough, it leads to what is missing.
pub fn switch(a: &App, on: bool) {
    match a.status() {
        Status::Active | Status::Paused | Status::PausedAfterCrashes => a.set_paused(!on),
        Status::Broken => super::setup::restart(),
        _ => a.interface.show_setup(a, true),
    }
    a.refresh();
}

/// The status in a word or two, for places next to a switch.
pub fn brief(s: Status) -> &'static str {
    match s {
        Status::Active => t("sidebar|mou is on"),
        Status::Paused => t("sidebar|Paused"),
        Status::Starting => s.text(),
        Status::NoPermission | Status::NeedsRestart => t("Not set up yet"),
        _ => t("Switched off"),
    }
}

impl Power {
    fn new() -> (Self, View) {
        let text = Label::new("", Style::Body).single_line();
        let toggle = Switch::new(t("mou is on"), |on| act(|a| switch(a, on)));
        let view = row(8.0, Align::Center, vec![text.view(), spacer(), toggle.view()]);
        (Self { text, switch: toggle }, view)
    }

    fn update(&self, s: Status) {
        self.switch.set(s == Status::Active);
        self.text.set(brief(s));
    }
}

impl Main {
    pub fn new() -> Self {
        let rule = MenuButton::new(t("Settings for"), scope::menu);
        let tools = vec![
            Tool {
                id: "rule",
                title: t("Settings for").into(),
                kind: ToolKind::Control(rule.view().max_width(240.0)),
            },
            Tool {
                id: "undo",
                title: t("Undo the last change").into(),
                kind: ToolKind::Button { symbol: "arrow.uturn.backward", run: Box::new(|| act(undo::undo)) },
            },
        ];
        let (power, footer) = Power::new();
        let groups = groups();
        let tabs: Vec<Tab> = groups.iter().flat_map(|g| g.1.clone()).collect();
        let shell = Shell::new((780.0, 640.0), groups, &footer, tools);
        shell.on_page(|id| {
            with(|a| a.interface.show_window(a, Some(id)));
        });
        shell.window().on_undo(|| with(undo::can_undo) == Some(true), || act(undo::undo));
        shell.window().on_close(|| {
            with(|a| {
                a.events.send(Message::Trace(false));
                a.interface.remember_window(a);
                a.save_now();
                a.interface.closed();
            });
        });
        Self {
            shell,
            tabs,
            pages: Default::default(),
            current: Cell::new(0),
            banner: Banner::new(),
            power,
            rule,
            sidebar: Cell::new(None),
            clock: Timer::new(|| {
                with(|a| a.interface.tick(a));
            }),
            last_cpu: RefCell::new(None),
        }
    }

    pub fn window(&self) -> &Window {
        self.shell.window()
    }

    pub fn current(&self) -> &'static str {
        PAGES[self.current.get()]
    }

    /// The page that is open.
    fn page(&self) -> &Open {
        self.pages[self.current.get()].get_or_init(|| Open::new(self.current()))
    }

    fn live(&self) -> Option<&Live> {
        self.pages.iter().filter_map(OnceCell::get).find_map(|p| p.live.as_ref())
    }

    #[cfg(debug_assertions)]
    pub fn fills_window(&self) -> bool {
        self.page().view.fills_its_place()
    }

    /// How the user leaves the window.
    pub fn left_as(&self) -> state::Window {
        state::Window {
            page: self.current().into(),
            frame: self.window().place().map(|p| [p.x, p.y, p.width, p.height]),
            sidebar_hidden: self.shell.is_sidebar_hidden(),
            sidebar_width: self.shell.sidebar_width().or(self.sidebar.get()),
        }
    }

    /// Before the window opens, everything goes back to how the user left it.
    pub fn restore(&self, w: &state::Window) {
        // What version 1.1 opened with was wider than its content. Any other size is a choice of the user.
        let frame = w.frame.filter(|f| f[2..] != [900.0, 700.0]);
        if let Some([x, y, width, height]) = frame {
            self.window().put(Place { x, y, width, height });
        }
        if let Some(width) = w.sidebar_width {
            self.shell.set_sidebar_width(width);
            self.sidebar.set(Some(width));
        }
        self.shell.hide_sidebar(w.sidebar_hidden);
        if let Some(i) = PAGES.iter().position(|id| *id == w.page) {
            self.current.set(i);
        }
    }

    pub fn is_sidebar_hidden(&self) -> bool {
        self.shell.is_sidebar_hidden()
    }

    pub fn hide_sidebar(&self, hide: bool) {
        if hide {
            self.sidebar.set(self.shell.sidebar_width().or(self.sidebar.get()));
        }
        self.shell.hide_sidebar(hide);
    }

    pub fn show(&self, app: &App, page: Option<&str>) {
        self.window().finish_editing();
        if let Some(i) = page.and_then(|p| PAGES.iter().position(|id| *id == p)) {
            self.current.set(i);
        }
        let i = self.current.get();
        let page = self.page();
        // The banner moves to the page that is open.
        page.banner.set(self.banner.view());
        let changed = self.shell.show_page(&self.tabs[i], &page.view);
        let inspecting = PAGES[i] == "inspector";
        app.events.send(Message::Trace(inspecting));
        self.clock.set(inspecting.then(|| time::now() + SEC / 4));
        if changed {
            ui::at_once(|| self.refresh(app));
        } else {
            self.refresh(app);
        }
        self.window().show();
    }

    pub fn refresh(&self, app: &App) {
        let news = self.banner.update(app);
        // The place itself, because an empty one would leave a gap.
        self.page().banner.view().set_hidden(!news);
        self.power.update(app.status());
        let config = app.config();
        let cx = Cx::new(app, &config, app.interface.selected());
        let i = self.current.get();

        let of_a_rule = i < OF_A_RULE && !config.rules.is_empty();
        let name = rule_title(cx.selected, &cx.own);
        let who = pages::rules::describe_rule(&cx.own);
        // The toolbar would break a long one into two lines.
        self.rule.set_title(&short(&name, 28));
        self.rule.set_name(&tf!("Settings for: {}", name));
        // The name often says it already.
        let who = if who.to_lowercase() == name.to_lowercase() { String::new() } else { who };
        self.shell.set_subtitle(if of_a_rule { &who } else { "" });
        self.shell.show_tool("rule", of_a_rule, true);
        self.shell.show_tool("undo", true, undo::can_undo(app));

        let broken = app.store.borrow().error().is_some();
        self.page().page.updates.run(&cx, broken);
        self.show_traces(app);
    }

    pub fn show_traces(&self, app: &App) {
        if self.current() == "inspector"
            && let Some(l) = self.live().filter(|l| !l.paused.get())
        {
            l.list.set(pages::inspector::rows(app), None);
        }
    }

    pub fn show_latency(&self, l: &crate::threads::latency::Summary) {
        if let Some(live) = self.live() {
            live.numbers.set_latency(l);
        }
    }

    pub fn pause_traces(&self, on: bool) {
        if let Some(l) = self.live() {
            l.paused.set(on);
            l.stop.set_hidden(on);
            l.go_on.set_hidden(!on);
        }
    }

    pub fn tick(&self, app: &App) {
        if !self.window().is_visible() || self.current() != "inspector" {
            return self.clock.set(None);
        }
        let now = time::now();
        let (memory, cpu) = mou_sys::prefs::resources();
        let share = self
            .last_cpu
            .replace(Some((now, cpu)))
            .map(|(t, c)| (cpu - c) as f64 / (now - t).max(1) as f64 * 100.0);
        if let Some(l) = self.live() {
            l.numbers.set(memory, share);
        }
        app.events.send(Message::TellLatency);
        self.clock.set(Some(now + SEC));
    }
}

fn column_of(banner: &Holder, p: &Page) -> View {
    sections(26.0, vec![banner.view(), p.view.clone()])
}

impl super::Interface {
    pub(super) fn pause_traces(&self, on: bool) {
        if let Some(s) = &*self.main.borrow() {
            s.pause_traces(on);
        }
    }

    fn tick(&self, app: &App) {
        let s = self.main.borrow().clone();
        if let Some(s) = s {
            s.tick(app);
        }
    }
}
