//! Pictures of every window, for checking the interface during development.

use super::{Interface, mapping, setup, window};
use crate::app::App;
use mou_core::config::{Language, Smoothing};
use mou_core::text::{self, Lang};
use mou_core::types::MS;
use mou_sys::runloop::Timer;
use mou_sys::time;
use mou_sys::ui::{self, Window};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

/// The window itself and not its place in the interface, which has to stay free while a picture takes its time.
fn kept<T>(window: &RefCell<Option<Rc<T>>>) -> Option<Rc<T>> {
    window.borrow().clone()
}

/// Does something so many milliseconds from now, unless the timer is dropped before.
fn after(ms: u64, f: impl FnMut() + 'static) -> Timer {
    let t = Timer::new(f);
    t.set(Some(time::now() + ms * MS));
    t
}

impl Interface {
    /// Draws every window into image files.
    pub fn snapshots(&self, app: &App, folder: &Path) {
        let only = std::env::var("MOU_SNAPSHOT_LOOK").unwrap_or_default();
        // The rule to show, counted from 1.
        let rule = std::env::var("MOU_SNAPSHOT_RULE").ok().and_then(|r| r.parse::<usize>().ok());
        // The development program has no icon of its own.
        if let Some(f) = std::env::var_os("MOU_SNAPSHOT_ICON") {
            mou_sys::ui::use_icon(Path::new(&f));
        }
        for state in std::env::var("MOU_SNAPSHOT_STATE").unwrap_or_default().split(',') {
            app.pretend(state);
        }
        // Another size of the main window, such as 760x480. Needs `size` in MOU_PRETEND to be larger than the display.
        let size = std::env::var("MOU_SNAPSHOT_SIZE").ok().and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?))
        });
        // Only some of the windows, by the start of their names.
        let wanted = std::env::var("MOU_SNAPSHOT_ONLY").unwrap_or_default();
        self.selected.set(rule.map_or(0, |r| r.saturating_sub(1)));
        if wanted == "load" {
            return self.measure(app, &folder.join("load.txt"));
        }
        for dark in [false, true] {
            if (only == "dark" && !dark) || (only == "light" && dark) {
                continue;
            }
            let look = if dark { "dark" } else { "light" };
            let want = |name: &str| wanted.is_empty() || wanted.split(',').any(|x| name.starts_with(x));
            let draw = |name: &str, w: &Window| {
                w.snapshot(&folder.join(format!("{name}-{look}.png")), dark);
                if std::env::var_os("MOU_SNAPSHOT_KEYS").is_some() {
                    let text = w.key_order().join("\n");
                    let _ = std::fs::write(folder.join(format!("{name}-keys.txt")), text);
                }
                for u in w.unnamed() {
                    eprintln!("{name}: no name for VoiceOver: {u}");
                }
            };
            // Without the permission, there is no main window.
            let missing = setup::is_missing(app.status());
            for page in window::PAGES.into_iter().filter(|p| want(p) && !missing) {
                self.show_window(app, Some(page));
                if let Some(m) = kept(&self.main) {
                    if let Some((width, height)) = size {
                        m.window().picture_size(width, height);
                    }
                    draw(page, m.window());
                    if !dark && size.is_none() && wanted.is_empty() {
                        m.window().scroll_to_end();
                        m.window().snapshot(&folder.join(format!("{page}-end.png")), dark);
                    }
                }
            }
            for tab in ["general", "updates", "advanced"].into_iter().filter(|_| want("settings")) {
                self.show_settings(app, Some(tab));
                if let Some(p) = kept(&self.prefs) {
                    draw(&format!("settings-{tab}"), p.window());
                }
            }
            if want("setup") {
                self.show_setup(app, false);
                if let Some(s) = self.setup() {
                    if !missing {
                        s.start();
                        s.refresh(app);
                    }
                    draw("setup", s.window());
                    if missing {
                        s.show_trouble();
                        draw("setup-again", s.window());
                    }
                    s.window().close();
                }
                if missing {
                    continue;
                }
            }
            if want("character") {
                self.show_window(app, Some("scrolling"));
                if let Some(m) = kept(&self.main) {
                    let file = folder.join(format!("character-{look}.png"));
                    m.window().picture_of_menu("Character", &file, dark);
                }
            }
            // In the middle of a movement: the picture is taken 1.2 seconds after it was asked for.
            if want("moving") {
                self.show_window(app, Some("scrolling"));
                if let Some(m) = kept(&self.main) {
                    let w = m.window().clone();
                    let _notch = after(800, move || {
                        w.click("Turn One Notch");
                    });
                    draw("moving-notch", m.window());
                    self.show_window(app, Some("pointer"));
                    let pictures = Rc::new(m.window().pictures());
                    let _trail: Vec<_> = (0..150_u32)
                        .map(|i| {
                            let (all, a) = (pictures.clone(), f64::from(i) / 30.0);
                            let at = (260.0 + 200.0 * a.sin(), 84.0 + 60.0 * (a * 1.7).cos());
                            after(u64::from(i) * 8, move || all.iter().for_each(|p| p.point_at(at.0, at.1)))
                        })
                        .collect();
                    draw("moving-trail", m.window());
                }
            }
            if want("menu") {
                self.menu.picture(&folder.join(format!("menu-{look}.png")), dark, None);
                let file = folder.join(format!("menu-open-{look}.png"));
                self.menu.picture(&file, dark, Some(text::t("Profile")));
            }
            // Glass shows only on the screen. This leaves the panel open below its icon for a picture of the display.
            if wanted == "hold" {
                self.menu.hold(dark);
                continue;
            }
            if want("offer") {
                let notes: serde_json::Value =
                    serde_json::from_str(include_str!("../../../../assets/release.json")).unwrap_or_default();
                let notes = notes[if text::lang() == Lang::Vietnamese { "vi" } else { "en" }].as_str();
                self.show_window(app, Some("scrolling"));
                for file in ["offer", "offer-alone"] {
                    mou_sys::ui::picture_next(&format!("{file}-{look}.png"));
                    super::offer_update("1.2.0", "1.2.1", notes.unwrap_or_default(), false);
                    if let Some(m) = kept(&self.main) {
                        m.window().close();
                    }
                }
            }
            if want("report") {
                self.show_settings(app, Some("updates"));
                for file in ["report", "report-open"] {
                    mou_sys::ui::picture_next(&format!("{file}-{look}.png"));
                    super::report::open(app);
                }
            }
            if want("alert") {
                self.show_window(app, Some("scrolling"));
                mou_sys::ui::picture_next(&format!("alert-{look}.png"));
                if app.store.borrow().error().is_some() {
                    app.edit(|c| c.rules.clear());
                } else {
                    super::pages::scrolling::join();
                }
            }
            if wanted == "rehearsal" {
                let text = self.rehearse(app).join("\n");
                let _ = std::fs::write(folder.join("rehearsal.txt"), text);
                self.show_window(app, Some("history"));
                if let Some(m) = kept(&self.main) {
                    draw("many-versions", m.window());
                }
                self.show_window(app, Some("rules"));
                if let Some(m) = kept(&self.main) {
                    draw("rehearsal", m.window());
                }
                continue;
            }
            if !want("mapping") {
                continue;
            }
            self.show_window(app, Some("buttons"));
            self.edit_mapping(app, &mapping::Edit::Existing(0));
            if let Some(e) = kept(&self.editor) {
                draw("mapping", e.window());
            }
            self.close_editor();
        }
    }

    /// Uses the real controls and says what became of each step.
    fn rehearse(&self, app: &App) -> Vec<String> {
        self.show_window(app, Some("rules"));
        let Some(m) = self.main.borrow().clone() else { return vec!["no window".into()] };
        let w = m.window();
        let mut out = Vec::new();
        let mut say = |step: &str, ok: bool| out.push(format!("{} {step}", if ok { "ok  " } else { "FAIL" }));
        let rule = || app.config().rules.get(self.selected()).cloned().unwrap_or_default();
        let count = || app.config().rules.len();

        let before = count();
        say("a rule for an app", w.choose("Add a rule", &["An App", "Finder"]).is_ok());
        say("  it is chosen", count() == before + 1 && rule().when.app == ["com.apple.finder"]);
        let _ = w.choose("Add a rule", &["An App", "Finder"]);
        say("  the same choice makes no second one", count() == before + 1);
        say("a rule for a device", w.choose("Add a rule", &["A Device", "Office Mouse"]).is_ok());
        say("  it is chosen", rule().when.device.name.as_deref() == Some("Office Mouse"));
        say("a rule for all trackpads", w.choose("Add a rule", &["All Trackpads"]).is_ok());
        say("  it is chosen", rule().when.device.kind == Some(mou_core::types::DeviceKind::Trackpad));
        say("type the name of a rule", w.type_into("Name of the rule", "My trackpad"));
        say("  it has the name", rule().name == "My trackpad");
        say("type an app by name", w.type_into("Apps", "Finder, com.example.*"));
        say("  its ID is stored", rule().when.app == ["com.apple.finder", "com.example.*"]);
        say("ignore the rules above", w.click("Ignore the rules above") && rule().start_over);
        let at = self.selected();
        say("move up", w.click("Move the rule up") && self.selected() + 1 == at);
        let all = count();
        say("duplicate", w.click("Duplicate") && count() == all + 1);
        // Changes in quick succession are saved, and undone, as one.
        app.save_now();
        say("remove", w.click("Remove the rule") && count() == all);
        say("undo", {
            app.save_now();
            super::undo::undo(app);
            count() == all + 1
        });
        say("add a profile", w.click("Add a Profile") && app.config().profiles.len() == 1);
        say("open the settings", w.click("Show Its Settings") && m.current() == "scrolling");

        self.select(app, 0);
        let reverse = || rule().scroll.vertical.and_then(|v| v.reverse);
        let old = reverse();
        say("reverse", w.click("Reverse direction") && reverse() != old);
        say(
            "  and out of the rule",
            w.click("Take “Reverse direction” out of this rule") && reverse().is_none(),
        );
        app.edit(|c| c.rules[0].scroll.vertical.get_or_insert_default().smooth = Some(Smoothing::EaseInOut));
        say("a character", w.choose("Character", &["Smooth"]).is_ok());
        let kind = rule().scroll.vertical.and_then(|v| v.smooth);
        say("  it is stored", kind == Some(Smoothing::Smooth));
        say("type a speed", w.type_into("Speed, exact value", "2,5"));
        let speed = rule().scroll.vertical.and_then(|v| v.feel).map(|f| f.speed);
        say("  it is stored", speed == Some(2.5));

        self.show_window(app, Some("pointer"));
        let linear = || rule().pointer.linear;
        let old = linear();
        say("acceleration", w.click("Acceleration") && linear() == Some(old != Some(true)));
        // Without acceleration, macOS has another number for the speed.
        let speed = || {
            let p = rule().pointer;
            if p.linear == Some(true) { p.acceleration } else { p.speed }
        };
        say("type a pointer speed", w.type_into("Speed, exact value", "0.4") && speed().is_some());
        say("a button for the precise pointer", w.click("Choose a Button…") && m.current() == "buttons");
        let e = self.editor.borrow().clone();
        let maps = || rule().buttons.map.map_or(0, |m| m.0.len());
        let old = maps();
        say("  save it", e.is_some_and(|e| e.window().click("Save")) && maps() == old + 1);

        let last = maps() - 1;
        self.edit_mapping(app, &mapping::Edit::Existing(last));
        let e = self.editor.borrow().clone();
        say("  remove it", e.is_some_and(|e| e.window().click("Remove")) && maps() == last);

        self.show_settings(app, None);
        let first = || kept(&self.prefs).is_some_and(|p| p.window().is_first());
        say("the settings open in front of the main window", first());
        self.reopen(app);
        say("  and stay there when mou is opened again", first());
        kept(&self.prefs).iter().for_each(|p| p.window().close());

        // The panel in the menu bar, through the session that macOS has for it.
        w.close();
        let menu = &self.menu;
        menu.click_icon();
        say("the icon opens its panel", menu.is_open());
        let first = menu.press(125);
        say("  the keyboard chooses a row", first.is_some());
        say("  and goes around", menu.press(126) == Some(text::t("Quit mou").into()));
        menu.press(53);
        say("  Escape closes it", menu.is_closed());
        menu.click_icon();
        let open = menu.is_open();
        self.show_window(app, None);
        say("  and another window", open && menu.is_closed());
        w.close();
        say("a row of it", menu.choose(&[text::t("Open mou")]).is_ok() && self.is_open());
        app.edit(|c| c.set_off_in("com.apple.finder", "Finder", false));
        let profile = app.config().profiles.first().map(|p| p.name.clone()).unwrap_or_default();
        say("a profile", menu.choose(&[text::t("Profile"), &profile]).is_ok());
        say("  it is chosen", app.state.borrow().content().profile.as_ref() == Some(&profile));
        app.set_profile(None);
        say("closed panels are let go", menu.left_after(10) <= 1);

        self.show_settings(app, Some("general"));
        let prefs = kept(&self.prefs);
        let switch = || prefs.as_ref().is_some_and(|p| p.window().click("Show mou in the menu bar"));
        say("hide the icon", self.menu.is_shown() && switch() && !self.menu.is_shown());
        w.close();
        prefs.iter().for_each(|p| p.window().close());
        // What happens when somebody opens mou while it runs.
        self.show_main(app);
        say(
            "  opening mou again shows its window",
            kept(&self.main).is_some_and(|m| m.window().is_visible()),
        );
        say("show the icon again", switch() && self.menu.is_shown());

        // One window at a time, from the first start on.
        let main = || self.main.borrow().as_ref().is_some_and(|m| m.window().is_visible());
        let setup = || self.setup().is_some_and(|s| s.window().is_visible());
        let become_ = |state: &str| {
            let old = app.status();
            app.pretend(state);
            self.status_changed(app, old, app.status());
        };
        become_("permission");
        say("the permission is gone: only the setup is open", setup() && !main());
        self.show_window(app, Some("rules"));
        say("  and nothing leads around it", setup() && !main());
        become_("active");
        say("  it is back: only the main window is open", main() && !setup());
        self.main.borrow().iter().for_each(|m| m.window().close());
        become_("permission");
        say("without a window: the setup opens", setup() && !main());
        app.edit(|c| *c = mou_core::config::Config::starter());
        become_("active");
        say("a new user: the same window has the first settings", setup() && !main());
        let started = self.setup().is_some_and(|s| s.has_started());
        say("  they are there", started);
        let s = self.setup();
        say("  reverse", s.as_ref().is_some_and(|s| s.window().click("Reverse the wheel")) && setup());
        say("  done: no window is left", s.is_some_and(|s| s.window().click("Done")) && !setup() && !main());
        app.edit(|c| *c = mou_core::config::Config::starter());
        self.show_main(app);
        say("  and they do not come back", main() && !setup());

        // The main menu comes with the first window and follows the language.
        let titles = |l: Language| {
            app.edit(|c| c.general.language = l);
            app.set_language();
            ui::main_menu_titles()
        };
        let before = app.config().general.language;
        let (vi, en) = (titles(Language::Vietnamese), titles(Language::English));
        titles(before);
        say("the main menu follows the language", en.len() > 3 && en.len() == vi.len() && en != vi);

        // A hidden page keeps its size, whatever happens to the window.
        if let Some(m) = kept(&self.main) {
            let fits = |page: &str| {
                self.show_window(app, Some(page));
                m.fills_window()
            };
            say("a page fills the window", fits("rules") && fits("devices"));
            for (name, size) in
                [("  also a larger one", (1100.0, 800.0)), ("  and a smaller one", (780.0, 500.0))]
            {
                m.window().resize(size.0, size.1);
                say(name, m.fills_window() && fits("rules") && fits("devices"));
            }
        }

        // Closed windows are let go. That must not be noticed when they open again.
        self.show_window(app, Some("devices"));
        self.show_settings(app, Some("advanced"));
        self.forget_closed();
        say("open windows stay", main() && self.prefs.borrow().is_some());
        self.main.borrow().clone().iter().for_each(|m| m.window().close());
        self.prefs.borrow().clone().iter().for_each(|p| p.window().close());
        self.forget_closed();
        let gone = self.main.borrow().is_none() && self.prefs.borrow().is_none() && self.setup().is_none();
        say("closed windows are let go", gone);
        self.show_main(app);
        let page = self.main.borrow().as_ref().map(|m| m.current());
        say("  the main window opens at the same page", page == Some("devices"));
        self.show_settings(app, None);
        let tab = self.prefs.borrow().as_ref().map(|p| p.current());
        say("  and the settings at the same tab", tab == Some("advanced"));
        self.prefs.borrow().clone().iter().for_each(|p| p.window().close());
        out
    }
}
