//! The main window: the pages in a sidebar, the switch for mou below them, and a toolbar.

use super::bind::{Cx, Updates, rule_title};
use super::pages;
use crate::app::{App, Status, act, with};
use crate::threads::events::Message;
use mou_core::text::t;
use mou_core::tf;
use mou_core::types::SEC;
use mou_sys::runloop::Timer;
use mou_sys::time;
use mou_sys::ui::{
    Align, Button, Holder, Label, Popup, Shell, Style, Switch, Symbol, Tab, TextArea, Tool, ToolKind, View,
    Window, card, column, padded, row, scroller, sections, spacer,
};
use std::cell::{Cell, RefCell};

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
            vec![
                tab("rules", t("Rules"), "square.3.layers.3d"),
                tab("devices", t("Devices"), "cable.connector.horizontal"),
            ],
        ),
        (
            "mou".into(),
            vec![
                tab("inspector", t("Inspector"), "waveform.path.ecg"),
                tab("history", t("History"), "clock.arrow.circlepath"),
                tab("general", t("General"), "gearshape"),
            ],
        ),
    ]
}

pub const PAGES: [&str; 8] =
    ["scrolling", "pointer", "buttons", "rules", "devices", "inspector", "history", "general"];

/// The pages whose settings belong to a rule.
const OF_A_RULE: usize = 3;

/// A page and how it keeps up to date.
pub struct Page {
    pub view: View,
    pub updates: Updates,
}

/// The parts of the inspector that change all the time.
pub struct Live {
    pub list: TextArea,
    pub numbers: pages::inspector::Numbers,
    pub paused: Cell<bool>,
}

/// Says what is wrong and offers the way out, above the page.
struct Banner {
    view: View,
    title: Label,
    text: Label,
    button: Button,
    /// Goes back to the last valid version of the file.
    undo: Button,
}

/// The switch at the bottom of the sidebar.
struct Power {
    symbol: Symbol,
    text: Label,
    switch: Switch,
}

pub struct Settings {
    shell: Shell,
    tabs: Vec<Tab>,
    pages: Vec<(Page, View, Holder)>,
    current: Cell<usize>,
    banner: Banner,
    power: Power,
    rule: Popup,
    rules: RefCell<Vec<String>>,
    live: Live,
    clock: Timer,
    /// The inspector compares CPU time over this period.
    last_cpu: RefCell<Option<(u64, u64)>>,
}

impl Banner {
    fn new() -> Self {
        let title = Label::new("", Style::Heading);
        let text = Label::new("", Style::Note);
        let button = Button::new("", || act(banner_clicked));
        let undo = Button::new(t("Undo the Mistake"), || act(pages::history::undo));
        let symbol = Symbol::new("exclamationmark.triangle.fill", 20.0);
        symbol.tint(Some(super::art::EMBER));
        let content = row(
            12.0,
            Align::Center,
            vec![
                symbol.view(),
                sections(2.0, vec![title.view(), text.view()]),
                spacer(),
                column(6.0, vec![button.view(), undo.view()]),
            ],
        );
        Self { view: card(vec![padded(content, 14.0, 11.0)]), title, text, button, undo }
    }

    /// Returns whether there is something to say.
    fn update(&self, app: &App) -> bool {
        let error = app.store.borrow().error().cloned();
        let (title, text, button) = match &error {
            Some(e) => (
                tf!("config.toml has a mistake in line {}", e.line),
                format!("{}\n{}", e.message, t("Until it is fixed, mou uses the last valid settings.")),
                t("Open File"),
            ),
            None if app.status() == Status::Active && app.other_app().is_some() => {
                let name = app.other_app().unwrap_or_default();
                (
                    tf!("{} is running too", name),
                    t("Both change the same mouse, and what they do adds up: reversed twice is not reversed. It is best to use only one.").into(),
                    t("Keep Both"),
                )
            }
            None => {
                let (text, button) = match app.status() {
                    Status::Active | Status::Starting | Status::Paused => ("", ""),
                    Status::NoPermission => (
                        t("Without it, mou cannot change anything. You can already look around."),
                        t("Set Up…"),
                    ),
                    Status::NeedsRestart => (t("macOS asks for this once."), t("Set Up…")),
                    Status::PausedAfterCrashes | Status::Broken => {
                        (t("Your mouse works as without mou."), t("Resume"))
                    }
                };
                (app.status().text().to_string(), text.to_string(), button)
            }
        };
        self.title.set(&title);
        self.text.set(&text);
        self.button.set_title(button);
        self.undo.view().set_hidden(error.is_none());
        !button.is_empty()
    }
}

impl Power {
    fn new() -> (Self, View) {
        let symbol = Symbol::new("computermouse.fill", 15.0);
        let text = Label::new("", Style::Body).single_line();
        let switch = Switch::new(t("mou is on"), |on| {
            with(|a| match a.status() {
                Status::Active | Status::Paused | Status::PausedAfterCrashes | Status::Broken => {
                    a.set_paused(!on);
                }
                // The switch cannot do it alone, so it leads to what is missing.
                _ => a.interface.show_setup(a),
            });
            act(App::refresh);
        });
        let view = row(13.0, Align::Center, vec![symbol.view(), text.view(), spacer(), switch.view()]);
        (Self { symbol, text, switch }, view)
    }

    fn update(&self, s: Status) {
        let on = s == Status::Active;
        self.switch.set(on);
        self.text.set(match s {
            Status::Active => t("sidebar|mou is on"),
            Status::Paused => t("sidebar|Paused"),
            Status::Starting => s.text(),
            Status::NoPermission | Status::NeedsRestart => t("Not set up yet"),
            _ => t("Switched off"),
        });
        self.symbol.set(if on { "computermouse.fill" } else { "computermouse" });
        self.symbol.tint(on.then_some(super::art::TIDE));
    }
}

impl Settings {
    pub fn new() -> Self {
        let rule = Popup::new(t("Rule to change"), &[t("All mice")], |i| {
            with(|a| a.interface.select(a, i));
        });
        let tools = vec![
            Tool { id: "rule", title: t("Rule to change").into(), kind: ToolKind::Control(rule.view()) },
            Tool {
                id: "undo",
                title: t("Undo the last change").into(),
                kind: ToolKind::Button {
                    symbol: "arrow.uturn.backward",
                    run: Box::new(|| act(pages::history::undo)),
                },
            },
        ];
        let (power, footer) = Power::new();
        let groups = groups();
        let tabs: Vec<Tab> = groups.iter().flat_map(|g| g.1.clone()).collect();
        let shell = Shell::new((936.0, 720.0), groups, &footer, tools);
        shell.on_page(|id| {
            with(|a| a.interface.show_settings(a, Some(id)));
        });
        shell.window().on_close(|| {
            with(|a| {
                a.events.send(Message::Trace(false));
                a.save_now();
            });
        });
        let (inspector, live) = pages::inspector::page();
        let pages = vec![
            pages::scrolling::page(),
            pages::pointer::page(),
            pages::buttons::page(),
            pages::rules::page(),
            pages::devices::page(),
            inspector,
            pages::history::page(),
            pages::general::page(),
        ];
        // Each page keeps its place when others are shown. The banner moves to the page that is open.
        let pages = pages
            .into_iter()
            .map(|p| {
                let banner = Holder::default();
                let view = scroller(column_of(&banner, &p));
                (p, view, banner)
            })
            .collect();
        Self {
            shell,
            tabs,
            pages,
            current: Cell::new(0),
            banner: Banner::new(),
            power,
            rule,
            rules: RefCell::default(),
            live,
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

    pub fn show(&self, app: &App, page: Option<&str>) {
        self.window().finish_editing();
        if let Some(i) = page.and_then(|p| PAGES.iter().position(|id| *id == p)) {
            self.current.set(i);
        }
        let i = self.current.get();
        let (_, view, banner) = &self.pages[i];
        banner.set(&self.banner.view);
        self.shell.show_page(&self.tabs[i], view);
        let inspecting = PAGES[i] == "inspector";
        app.events.send(Message::Trace(inspecting));
        self.clock.set(inspecting.then(|| time::now() + SEC / 4));
        self.refresh(app);
        self.window().show();
    }

    pub fn refresh(&self, app: &App) {
        let news = self.banner.update(app);
        // The place itself, because an empty one would leave a gap.
        self.pages[self.current.get()].2.view().set_hidden(!news);
        self.power.update(app.status());
        let config = app.config();
        let cx = Cx { app, config: &config, selected: app.interface.selected() };
        let i = self.current.get();

        let titles: Vec<String> = config.rules.iter().enumerate().map(|(i, r)| rule_title(i, r)).collect();
        if *self.rules.borrow() != titles {
            self.rule.set_items(&titles);
            self.rules.replace(titles);
        }
        self.rule.select(cx.selected);
        self.shell.show_tool("rule", i < OF_A_RULE && !config.rules.is_empty(), true);
        self.shell.show_tool("undo", true, app.store.borrow().versions().len() > 1);

        self.pages[i].0.updates.run(&cx);
        self.show_traces(app);
    }

    pub fn show_traces(&self, app: &App) {
        if self.current() == "inspector" && !self.live.paused.get() {
            self.live.list.set(&pages::inspector::text(app), true);
        }
    }

    pub fn pause_traces(&self, on: bool) {
        self.live.paused.set(on);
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
        self.live.numbers.set(app, memory, share);
        self.clock.set(Some(now + SEC));
    }
}

fn column_of(banner: &Holder, p: &Page) -> View {
    sections(26.0, vec![banner.view(), p.view.clone()])
}

fn banner_clicked(a: &App) {
    if a.store.borrow().error().is_some() {
        let file = a.store.borrow().paths().config();
        return pages::general::open_file(&file);
    }
    match a.status() {
        Status::NoPermission | Status::NeedsRestart => a.interface.show_setup(a),
        Status::Active => a.accept_other_app(),
        _ => a.set_paused(false),
    }
}

impl super::Interface {
    pub(super) fn pause_traces(&self, on: bool) {
        if let Some(s) = &*self.settings.borrow() {
            s.pause_traces(on);
        }
    }

    fn tick(&self, app: &App) {
        let s = self.settings.borrow().clone();
        if let Some(s) = s {
            s.tick(app);
        }
    }
}
