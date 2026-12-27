//! Checks a running mou with real event taps, a real config file, and real pointer settings, and measures it.
//! Only the mouse is pretended: events are posted where those of real devices enter, and caught again before
//! any app sees them. A normal start never runs this.

use crate::app::{App, Status, with};
use crate::threads::events::Message;
use mou_core::config::Smoothing;
use mou_core::curve::{Drive, LINE_INPUT, Style};
use mou_core::types::{Button, DeviceId, DeviceKind, MS, Mods, Ns, Point, SEC};
use mou_store::Paths;
use mou_sys::tap::Tap;
use mou_sys::{prefs, rehearse, runloop, time, ui};
use std::cell::RefCell;
use std::fmt::Write;
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    Wheel(f64),
    Down(Button),
    Up(Button),
}

/// An event after mou.
#[derive(Clone, Copy, Debug)]
struct Seen {
    t: Ns,
    what: What,
}

const MOUSE: usize = 0;
const TRACKPAD: usize = 1;

struct Check {
    seen: Rc<RefCell<Vec<Seen>>>,
    report: String,
    failed: u32,
    paths: Paths,
    mouse: DeviceId,
    trackpad: DeviceId,
}

pub fn start() {
    let _ = std::thread::Builder::new().name("mou.rehearsal".into()).spawn(|| {
        let Some(paths) = Paths::from_env() else { return };
        let file = paths.data.join("report.txt");
        let text = run(paths).unwrap_or_else(|e| format!("FAILED  {e}\n"));
        // The script waits for this file, so it must appear complete.
        let _ = mou_store::write_atomically(&file, text.as_bytes());
        ui::on_main(ui::quit);
    });
}

/// Runs something on the main thread and waits for the result.
fn ask<T: Send + 'static>(f: impl FnOnce(&App) -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = channel();
    ui::on_main(move || {
        let _ = tx.send(with(f));
    });
    rx.recv_timeout(Duration::from_secs(5)).ok().flatten()
}

fn run(paths: Paths) -> Result<String, String> {
    let status = (0..100).find_map(|_| {
        std::thread::sleep(Duration::from_millis(100));
        ask(|a| a.status()).filter(|s| *s == Status::Active)
    });
    if status.is_none() {
        let s = ask(|a| a.status()).map_or("mou does not answer", Status::text);
        return Err(format!("mou is not active: {s}"));
    }
    let find = |kind: DeviceKind| {
        ask(move |a| a.mice().iter().find(|m| m.info.kind == kind).map(|m| m.id)).flatten()
    };
    let mouse = find(DeviceKind::Mouse).ok_or("no mouse is connected")?;
    // Without a trackpad, an unknown device takes its part.
    let trackpad = find(DeviceKind::Trackpad).unwrap_or(DeviceId(1));

    if std::env::var("MOU_REHEARSE").is_ok_and(|v| v == "app") {
        ask(move |a| a.events.send(Message::Rehearse([mouse, trackpad])));
        return play(&paths);
    }

    let seen: Rc<RefCell<Vec<Seen>>> = Rc::default();
    let s = seen.clone();
    let sink = Tap::after(move |e| {
        if !e.is_ours() && e.rehearsed().is_none() {
            return true;
        }
        use mou_core::engine::Kind;
        let what = match e.decode([0.0; 2], false) {
            Some(Kind::Wheel(_)) => Some(What::Wheel(e.scroll_points()[0])),
            Some(Kind::Down { button, .. }) => Some(What::Down(button)),
            Some(Kind::Up { button }) => Some(What::Up(button)),
            _ => None,
        };
        // Keys go on to macOS: the app switcher, for example, waits for the Command key.
        let pass = what.is_none();
        s.borrow_mut().extend(what.map(|what| Seen { t: time::now(), what }));
        pass
    })
    .ok_or("macOS did not allow the tap that watches the result")?;
    sink.enable(true);
    ask(move |a| a.events.send(Message::Rehearse([mouse, trackpad])));

    let mut c = Check { seen, report: String::new(), failed: 0, paths, mouse, trackpad };
    c.all();
    let end = if c.failed == 0 { "All checks passed".into() } else { format!("{} checks FAILED", c.failed) };
    let _ = writeln!(c.report, "{end}");
    Ok(c.report)
}

/// Uses the mouse in a real app, which receives everything. The file has one step per line.
fn play(paths: &Paths) -> Result<String, String> {
    let steps = std::fs::read_to_string(paths.data.join("steps.txt")).map_err(|e| e.to_string())?;
    let home = mou_sys::post::pointer();
    let (mut trace, mut held) = (String::new(), Mods::NONE);
    for step in steps.lines() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let _ = writeln!(trace, "{} {step}", now.as_millis());
        let words: Vec<&str> = step.split_whitespace().collect();
        let n = |i: usize| words.get(i).and_then(|w| w.parse::<i64>().ok()).unwrap_or(0);
        let button =
            || words.get(1).and_then(|w| w.parse::<Button>().ok()).ok_or(format!("bad step: {step}"));
        match words.first().copied().unwrap_or_default() {
            "at" => mou_sys::post::warp(Point::new(n(1) as f64, n(2) as f64)),
            "nudge" => rehearse::nudge(MOUSE, n(1), n(2)),
            "down" => rehearse::button(MOUSE, button()?, true),
            "up" => rehearse::button(MOUSE, button()?, false),
            "drag" => rehearse::drag(MOUSE, button()?, n(2), n(3)),
            "wheel" => rehearse::wheel_with(MOUSE, n(1) as i32, held),
            "key" => rehearse::key(n(1) as u16, Mods::NONE),
            // A name for the steps after it, for the trace.
            "part" => {}
            "hold" => {
                let (code, mods) = match words.get(1).copied().unwrap_or_default() {
                    "cmd" => (0x37, Mods::CMD),
                    "shift" => (0x38, Mods::SHIFT),
                    "option" => (0x3a, Mods::OPTION),
                    _ => (0x3b, Mods::CTRL),
                };
                rehearse::hold(code, mods);
                held = mods;
            }
            "release" => {
                rehearse::hold(0x37, Mods::NONE);
                held = Mods::NONE;
            }
            // Keys must never reach an app of the user that came to the front meanwhile.
            "front" => {
                let name = ask(|_| mou_sys::app::frontmost()).flatten().map(|(_, a)| a.name);
                if name.as_deref() != words.get(1).copied() {
                    let _ = mou_store::write_atomically(&paths.data.join("trace.txt"), trace.as_bytes());
                    return Err(format!("{name:?} is in front instead of {:?}", words.get(1)));
                }
            }
            "wait" => std::thread::sleep(Duration::from_millis(n(1) as u64)),
            _ => return Err(format!("bad step: {step}")),
        }
    }
    home.into_iter().for_each(mou_sys::post::warp);
    let _ = mou_store::write_atomically(&paths.data.join("trace.txt"), trace.as_bytes());
    Ok("done\n".into())
}

/// Everything applies to mice only.
fn config(more: &str) -> String {
    format!("version = 1\n\n[[rule]]\nname = \"Check\"\nwhen.device = {{ kind = \"mouse\" }}\n{more}\n")
}

impl Check {
    fn wait(&self, t: Ns) {
        let end = time::now() + t;
        while time::now() < end {
            runloop::run_for(5 * MS);
        }
    }

    fn collect(&self, t: Ns) -> Vec<Seen> {
        self.wait(t);
        self.seen.take()
    }

    fn check(&mut self, name: &str, ok: bool, detail: &str) {
        self.failed += u32::from(!ok);
        let _ = writeln!(self.report, "{}  {name}: {detail}", if ok { "ok    " } else { "FAILED" });
    }

    fn note(&mut self, text: &str) {
        let _ = writeln!(self.report, "        {text}");
    }

    /// Changes the file like a text editor would, and gives mou time to notice.
    fn write_config(&self, text: &str) {
        let _ = std::fs::write(self.paths.config(), text);
        self.wait(700 * MS);
        self.seen.take();
    }

    fn pointer(&self, id: DeviceId) -> [Option<i64>; 3] {
        ask(move |a| a.pointer_now(id)).unwrap_or_default()
    }

    /// The distance after one wheel step.
    fn one_step(&self, device: usize) -> f64 {
        self.seen.take();
        rehearse::wheel(device, 1);
        self.collect(300 * MS).iter().map(|s| if let What::Wheel(p) = s.what { p } else { 0.0 }).sum()
    }

    fn click(&self) -> Vec<What> {
        self.seen.take();
        rehearse::button(MOUSE, Button::BACK, true);
        self.wait(30 * MS);
        rehearse::button(MOUSE, Button::BACK, false);
        self.collect(200 * MS).iter().map(|s| s.what).collect()
    }

    fn all(&mut self) {
        if std::env::var("MOU_REHEARSE").is_ok_and(|v| v == "gestures") {
            return self.gestures();
        }
        self.write_config(&config(""));
        let plain = self.one_step(MOUSE);
        self.check("An empty rule changes nothing", plain > 0.0, &format!("one step gives {plain} px"));
        let before = (self.pointer(self.mouse), self.pointer(self.trackpad));

        let mapped = "scroll.vertical.reverse = true\npointer = { speed = 0.5, linear = true }\n\
                      buttons.map = [{ trigger = \"back\", press = \"button forward\" }]";
        self.write_config(&config(mapped));
        let (mouse, trackpad) = (self.one_step(MOUSE), self.one_step(TRACKPAD));
        self.check("The mouse scrolls in reverse", mouse == -plain, &format!("{plain} px became {mouse} px"));
        self.check("The trackpad does not", trackpad == plain, &format!("still {trackpad} px"));

        let got = self.click();
        let want = [What::Down(Button::FORWARD), What::Up(Button::FORWARD)];
        self.check("Back is mapped to forward", got == want, &format!("{got:?}"));

        let now = (self.pointer(self.mouse), self.pointer(self.trackpad));
        let changed = now.0 != before.0 && now.1 == before.1;
        self.check(
            "Pointer speed changes for the mouse only",
            changed,
            &format!("{:?} became {:?}, trackpad {:?}", before.0, now.0, now.1),
        );

        self.seen.take();
        rehearse::button(MOUSE, Button::BACK, true);
        self.wait(50 * MS);
        let _ = std::fs::write(self.paths.config(), config("scroll.vertical.reverse = true"));
        self.wait(700 * MS);
        rehearse::button(MOUSE, Button::BACK, false);
        let got: Vec<What> = self.collect(200 * MS).iter().map(|s| s.what).collect();
        self.check(
            "A press keeps its release when the config changes meanwhile",
            got == want,
            &format!("{got:?}"),
        );

        self.write_config(&config(mapped));
        self.write_config("version = 1\n[[rule]]\nscroll.vertical.reverse = \"maybe\"\n");
        let line = ask(|a| a.store.borrow().error().map(|e| e.line)).flatten();
        let still = self.one_step(MOUSE);
        self.check(
            "A mistake in the file is found, and the old settings stay",
            line == Some(3) && still == -plain,
            &format!("line {line:?}, one step gives {still} px"),
        );
        self.write_config(&config(mapped));

        self.panic(plain, before.0, now.0);
        self.gestures();
        self.smooth();
        self.load();
        self.write_config(&config(""));
        let after = self.pointer(self.mouse);
        self.check("The original pointer settings are back", after == before.0, &format!("{after:?}"));
    }

    fn panic(&mut self, plain: f64, original: [Option<i64>; 3], changed: [Option<i64>; 3]) {
        // Control-Option-Command-P, the standard shortcut.
        let press = || rehearse::key(0x23, Mods::CTRL.with(Mods::OPTION).with(Mods::CMD));
        press();
        self.wait(500 * MS);
        let status = ask(|a| a.status());
        let (step, pointer) = (self.one_step(MOUSE), self.pointer(self.mouse));
        self.check(
            "The panic shortcut stops everything",
            status == Some(Status::Paused) && step == plain && pointer == original,
            &format!("{status:?}, one step gives {step} px, pointer {pointer:?}"),
        );
        press();
        self.wait(500 * MS);
        let status = ask(|a| a.status());
        let (step, pointer) = (self.one_step(MOUSE), self.pointer(self.mouse));
        self.check(
            "Pressing it again continues",
            status == Some(Status::Active) && step == -plain && pointer == changed,
            &format!("{status:?}, one step gives {step} px"),
        );
        if status == Some(Status::Paused) {
            ask(|a| a.set_paused(false));
        }
    }

    /// Holds the middle button, moves the mouse in steps, and lets go.
    fn drag(&self, dx: i64, dy: i64) {
        rehearse::button(MOUSE, Button::MIDDLE, true);
        self.wait(30 * MS);
        for _ in 0..25 {
            rehearse::drag(MOUSE, Button::MIDDLE, dx / 25, dy / 25);
            self.wait(8 * MS);
        }
        rehearse::button(MOUSE, Button::MIDDLE, false);
        self.wait(1500 * MS);
    }

    fn gestures(&mut self) {
        let maps = "buttons.map = [\n\
            { trigger = \"middle\", drag = \"spaces\", click = \"drag-lock\" },\n\
            { trigger = \"button6\", click = \"space-right\" },\n\
            { trigger = \"button7\", click = \"space-left\" },\n\
            { trigger = \"forward\", press = \"slow-pointer\" },\n\
            { trigger = \"hold back > wheel-down\", action = \"next-app\" },\n\
            { trigger = \"hold back > wheel-up\", action = \"next-app\" },\n\
        ]\n";
        self.write_config(&config(maps));

        let start = rehearse::active_space();
        // To the right, or to the left if this is the last one.
        let mut way = -1;
        self.drag(way * 500, 0);
        if rehearse::active_space() == start {
            way = 1;
            self.drag(way * 500, 0);
        }
        let there = rehearse::active_space();
        self.drag(-way * 500, 0);
        let back = rehearse::active_space();
        self.check(
            "Holding the middle button and moving goes to the next space and back",
            there != start && back == start,
            &format!(
                "{start:?}, {there:?}, {back:?}, first to the {}",
                if way < 0 { "left" } else { "right" }
            ),
        );

        let mut spaces = vec![rehearse::active_space()];
        for b in if way < 0 { [5, 6, 5, 6] } else { [6, 5, 6, 5] } {
            rehearse::button(MOUSE, Button(b), true);
            self.wait(30 * MS);
            rehearse::button(MOUSE, Button(b), false);
            self.wait(900 * MS);
            spaces.push(rehearse::active_space());
        }
        self.check(
            "Buttons go to the next space and back",
            spaces[1] != start && spaces[2] == start && spaces[3] != start && spaces[4] == start,
            &format!("{spaces:?}"),
        );

        let before = rehearse::overview_is_open();
        self.drag(0, -400);
        let open = rehearse::overview_is_open();
        self.drag(0, -400);
        let after = rehearse::overview_is_open();
        self.check(
            "Moving up opens Mission Control, and doing it again closes it",
            open && !before && !after,
            &format!("open: {before}, {open}, {after}"),
        );

        self.seen.take();
        for _ in 0..2 {
            rehearse::button(MOUSE, Button::MIDDLE, true);
            self.wait(30 * MS);
            rehearse::button(MOUSE, Button::MIDDLE, false);
            self.wait(200 * MS);
        }
        let got: Vec<What> = self.seen.take().iter().map(|s| s.what).collect();
        let want = [What::Down(Button::LEFT), What::Up(Button::LEFT)];
        self.check("A locked drag lasts until the next click", got == want, &format!("{got:?}"));

        let normal = self.pointer(self.mouse);
        rehearse::button(MOUSE, Button::FORWARD, true);
        self.wait(300 * MS);
        let slow = self.pointer(self.mouse);
        rehearse::button(MOUSE, Button::FORWARD, false);
        self.wait(300 * MS);
        let after = self.pointer(self.mouse);
        self.check(
            "The pointer is slow only while the button is held",
            slow[0] > normal[0] && after == normal,
            &format!("{:?}, {:?}, {:?}", normal[0], slow[0], after[0]),
        );

        let front = || ask(|_| mou_sys::app::frontmost()).flatten().map(|(_, a)| a.name);
        let first = front();
        let mut apps = vec![];
        for _ in 0..2 {
            rehearse::button(MOUSE, Button::BACK, true);
            self.wait(50 * MS);
            rehearse::wheel(MOUSE, -1);
            self.wait(300 * MS);
            rehearse::button(MOUSE, Button::BACK, false);
            self.wait(900 * MS);
            apps.push(front());
        }
        self.check(
            "Back plus the wheel switches between two apps",
            apps[0] != first && apps[1] == first,
            &format!("{first:?}, {apps:?}"),
        );
    }

    fn smooth(&mut self) {
        self.write_config(&config("scroll.vertical = { smooth = \"ease-in-out\" }"));
        let mut turned = vec![];
        // Far from the pause that begins a new turn: there, a millisecond more or less changes the distance a lot.
        for _ in 0..10 {
            turned.push(time::now());
            rehearse::wheel(MOUSE, 1);
            self.wait(30 * MS);
        }
        let steps: Vec<(Ns, f64)> = self
            .collect(2 * SEC)
            .iter()
            .filter_map(|s| if let What::Wheel(p) = s.what { Some((s.t, p)) } else { None })
            // Without a distance, apps are only told that a touch or its momentum ends.
            .filter(|s| s.1 != 0.0)
            .collect();
        let total: f64 = steps.iter().map(|s| s.1).sum();
        // At the end, the page moves less than one pixel per frame, so frames without a step are right there.
        let moving = steps.windows(2).filter(|w| w[0].1.abs() >= 2.0 && w[1].1.abs() >= 2.0);
        let mut gaps: Vec<f64> = moving.map(|w| (w[1].0 - w[0].0) as f64 / 1e6).collect();
        gaps.sort_by(f64::total_cmp);
        let at = |q: f64| gaps.get((gaps.len() as f64 * q) as usize).copied().unwrap_or(0.0);
        let style = Style { kind: Smoothing::EaseInOut, feel: Smoothing::EaseInOut.feel() };
        let mut drive = Drive::new(style);
        for t in &turned {
            drive.push(*t, LINE_INPUT);
        }
        // Reading only at the end gives everything at once.
        let want = drive.read(turned[0] + 5 * SEC);
        self.check(
            "Smooth scrolling goes as far as the model says",
            (total / want - 1.0).abs() < 0.1 && steps.len() > 40 && steps.iter().all(|s| s.1 > 0.0),
            &format!(
                "{total} px in {} steps, {want:.0} px expected, the wrong way: {:?}",
                steps.len(),
                steps.iter().map(|s| s.1).filter(|s| *s < 0.0).collect::<Vec<_>>()
            ),
        );
        self.note(&format!(
            "time between steps: half under {:.1} ms, 95 % under {:.1} ms",
            at(0.5),
            at(0.95)
        ));

        for _ in 0..5 {
            rehearse::wheel(MOUSE, 1);
            self.wait(30 * MS);
        }
        self.seen.take();
        let turned = time::now();
        rehearse::wheel(MOUSE, -1);
        let back = self.collect(SEC);
        let first = back.iter().find(|s| matches!(s.what, What::Wheel(p) if p < 0.0));
        let delay = first.map(|s| (s.t - turned) as f64 / 1e6);
        let wrong: f64 = back
            .iter()
            .filter(|s| first.is_none_or(|f| s.t < f.t))
            .map(|s| if let What::Wheel(p) = s.what { p } else { 0.0 })
            .sum();
        self.check(
            "Turning the wheel back turns the movement at once",
            delay.is_some_and(|d| d < 60.0),
            &format!("after {delay:.1?} ms and {wrong} px"),
        );
    }

    fn load(&mut self) {
        let usage = |s: &Self, seconds: u64, work: &dyn Fn()| {
            let (_, cpu) = prefs::resources();
            let start = time::now();
            while time::now() - start < seconds * SEC {
                work();
                s.wait(25 * MS);
            }
            let (memory, after) = prefs::resources();
            s.seen.take();
            let share = (after - cpu) as f64 / (time::now() - start) as f64 * 100.0;
            (share, memory as f64 / 1_048_576.0)
        };
        // This loop itself wakes up 200 times a second, so this is an upper bound.
        let (cpu, memory) = usage(self, 10, &|| {});
        self.note(&format!("doing nothing (with this check running): {cpu:.2} % CPU, {memory:.1} MB"));
        let (cpu, memory) = usage(self, 20, &|| rehearse::wheel(MOUSE, 1));
        self.note(&format!("20 s of smooth scrolling, 40 notches a second: {cpu:.2} % CPU, {memory:.1} MB"));
        let l = ask(|a| a.events.latency()).flatten().unwrap_or_default();
        self.check(
            "99 % of all events wait less than 1 ms",
            l.count > 500 && l.p99 < 1000.0 && l.interruptions == 0,
            &format!(
                "{} events, half under {} µs, 99 % under {} µs, longest {:.0} µs, {} interruptions",
                l.count, l.p50, l.p99, l.max, l.interruptions
            ),
        );
    }
}

/// Sample the real callback while the isolated test app downloads and verifies an update.
/// Intercept only our marked wheel events before they can reach the foreground window.
#[cfg(feature = "update-test")]
pub(crate) fn during_update(events: &crate::threads::events::Events) {
    let Some(paths) = Paths::from_env() else { return };
    let Some(sink) = Tap::after(|e| e.rehearsed().is_none()) else { return };
    sink.enable(true);
    events.send(Message::Rehearse([DeviceId(777), DeviceId(778)]));
    for i in 0..1000 {
        rehearse::wheel(MOUSE, if i % 2 == 0 { 1 } else { -1 });
        let until = time::now() + 2 * MS;
        while time::now() < until {
            runloop::run_for(until.saturating_sub(time::now()));
        }
    }
    if let Some(s) = events.latency() {
        let summary = format!("{} {} {}", s.count, s.p99, s.interruptions);
        let _ = std::fs::write(paths.data.join("latency.txt"), summary);
    }
}
