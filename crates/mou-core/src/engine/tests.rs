use super::*;
use crate::config::parse;
use crate::types::SEC;

const MOUSE: DeviceId = DeviceId(1);
const PAD: DeviceId = DeviceId(2);
const OTHER: DeviceId = DeviceId(3);

fn info(kind: DeviceKind, product: u32) -> DeviceInfo {
    DeviceInfo {
        kind,
        vendor: 1,
        product,
        name: "Mouse".into(),
        serial: None,
        location: None,
        transport: "USB".into(),
        buttons: Some(5),
    }
}

/// Plays events and writes down what an app would see.
struct Sim {
    e: Engine,
    t: Ns,
    pos: Point,
    mods: Mods,
    device: Option<DeviceId>,
    log: Vec<String>,
    switching: bool,
    /// Buttons and keys an app believes are down.
    down: HashMap<String, i32>,
}

impl Sim {
    fn new(config: &str) -> Self {
        let timing = RepeatTiming { delay: 300 * MS, interval: 50 * MS };
        let mut e = Engine::new(Arc::new(parse(config).unwrap()), timing);
        e.device_added(MOUSE, info(DeviceKind::Mouse, 1));
        e.device_added(PAD, info(DeviceKind::Trackpad, 2));
        Self {
            e,
            t: SEC,
            pos: Point::new(100.0, 100.0),
            mods: Mods::NONE,
            device: Some(MOUSE),
            log: vec![],
            switching: false,
            down: HashMap::new(),
        }
    }

    fn mapped(maps: &str) -> Self {
        Self::new(&format!("[[rule]]\n{maps}"))
    }

    fn hold(&mut self, what: &str, by: i32) {
        let n = self.down.entry(what.to_string()).or_default();
        *n += by;
        assert!(*n >= 0, "{what} was released without a press: {:?}", self.log);
    }

    fn drain(&mut self) {
        let mut fx = vec![];
        self.e.take_effects(&mut fx);
        for f in fx {
            let line = match &f {
                Effect::Button { button, down, clicks, .. } => {
                    self.hold(&button.to_string(), if *down { 1 } else { -1 });
                    let n = if *clicks > 1 { format!("x{clicks}") } else { String::new() };
                    format!("{}{button}{n}", if *down { "+" } else { "-" })
                }
                Effect::Keys { combo, state } => {
                    let by = match state {
                        KeyState::Down => 1,
                        KeyState::Repeat => 0,
                        KeyState::Up => -1,
                    };
                    self.hold(&format!("key {combo}"), by);
                    format!("{}{combo}", ["-", "~", "+"][(by + 1) as usize])
                }
                Effect::Scroll(s) => format!("scroll {} {}", s.vertical.points, s.horizontal.points),
                Effect::Run(a) => a.to_string(),
                Effect::Navigate { forward } => if *forward { "swipe>" } else { "<swipe" }.into(),
                Effect::Touch { kind, phase, amount } => {
                    format!("{} {phase:?} {amount:.2}", format!("{kind:?}").to_lowercase())
                }
                Effect::Dock(d) => {
                    let moving = if d.speed == 0.0 { "" } else { " moving" };
                    match d.phase {
                        Phase::Began => self.hold("dock", 1),
                        Phase::Changed => self.hold("dock", 0),
                        Phase::Ended | Phase::Cancelled => self.hold("dock", -1),
                    }
                    format!("dock {:?} {:.2}{moving}", d.phase, d.progress)
                }
                Effect::Apps(a) => {
                    let was = i32::from(self.switching);
                    self.switching = *a != Apps::Done;
                    self.hold("apps", i32::from(self.switching) - was);
                    format!("apps {a:?}")
                }
                Effect::SlowPointer { on, .. } => {
                    self.hold("slow", if *on { 1 } else { -1 });
                    format!("slow {on}")
                }
                Effect::Warp(p) => format!("warp {} {}", p.x, p.y),
                Effect::AutoScrollMark(p) => format!("mark {}", p.is_some()),
                Effect::AskPressable { .. } => "ask".into(),
                Effect::WheelDetected { kind, .. } => format!("{kind:?}"),
            };
            self.log.push(line);
        }
    }

    fn send(&mut self, kind: Kind) -> Verdict {
        let ev = Event { t: self.t, device: self.device, mods: self.mods, pos: self.pos, kind };
        let v = self.e.handle(ev);
        self.drain();
        v
    }

    fn press(&mut self, b: &str) -> Verdict {
        self.press_n(b, 1)
    }

    fn press_n(&mut self, b: &str, clicks: u8) -> Verdict {
        let button: Button = b.parse().unwrap();
        let v = self.send(Kind::Down { button, clicks });
        let seen = match v {
            Verdict::Pass => button,
            Verdict::Button(b) => b,
            Verdict::Drop => return v,
            _ => panic!("{v:?}"),
        };
        self.hold(&seen.to_string(), 1);
        self.log.push(format!("+{seen}"));
        v
    }

    fn release(&mut self, b: &str) -> Verdict {
        let button: Button = b.parse().unwrap();
        let v = self.send(Kind::Up { button });
        let seen = match v {
            Verdict::Pass => button,
            Verdict::Button(b) => b,
            Verdict::Drop => return v,
            _ => panic!("{v:?}"),
        };
        self.hold(&seen.to_string(), -1);
        self.log.push(format!("-{seen}"));
        v
    }

    /// Lets time pass, with timers firing when they are due.
    fn wait(&mut self, ms: u64) {
        let end = self.t + ms * MS;
        while let Some(d) = self.e.next_deadline().filter(|d| *d <= end) {
            self.t = self.t.max(d);
            self.e.on_timer(self.t);
            self.drain();
        }
        self.t = end;
    }

    fn click(&mut self, b: &str) {
        self.press(b);
        self.wait(30);
        self.release(b);
        self.wait(30);
    }

    fn moves(&mut self, dx: f64, dy: f64, drag: Option<&str>) -> Verdict {
        self.pos = Point::new(self.pos.x + dx, self.pos.y + dy);
        self.t += 8 * MS;
        self.send(Kind::Move { dx, dy, drag: drag.map(|b| b.parse().unwrap()) })
    }

    fn wheel(&mut self, v: f64) -> Verdict {
        self.t += 30 * MS;
        self.send(Kind::Wheel(notch(v, 0.0)))
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.t += 8_333_333;
            if self.e.needs_frames() {
                self.e.on_frame(self.t);
                self.drain();
            }
        }
    }

    fn take(&mut self) -> String {
        std::mem::take(&mut self.log).join(" ")
    }

    fn scrolled(&mut self) -> i64 {
        let n = self
            .log
            .iter()
            .filter_map(|l| l.strip_prefix("scroll "))
            .map(|l| l.split(' ').next().unwrap().parse::<i64>().unwrap());
        let n = n.sum();
        self.log.clear();
        n
    }
}

fn notch(v: f64, h: f64) -> WheelInput {
    let axis = |n: f64| AxisDelta { notches: n, lines: n, whole: n, points: n * 10.0 };
    WheelInput { vertical: axis(v), horizontal: axis(h), ..Default::default() }
}

fn map(trigger: &str, rest: &str) -> String {
    format!("[[rule.buttons.map]]\ntrigger = \"{trigger}\"\n{rest}\n")
}

// ---- pass-through ----

#[test]
fn without_rules_nothing_changes() {
    let mut s = Sim::new("");
    assert_eq!(s.press("left"), Verdict::Pass);
    assert_eq!(s.moves(5.0, 5.0, Some("left")), Verdict::Pass);
    assert_eq!(s.release("left"), Verdict::Pass);
    assert_eq!(s.wheel(1.0), Verdict::Pass);
    assert_eq!(s.take(), "+left -left");
    assert!(!s.e.needs_motion() && !s.e.needs_frames() && s.e.next_deadline().is_none());
}

#[test]
fn a_release_without_a_press_passes() {
    let mut s = Sim::mapped(&map("back", "press = \"nothing\""));
    assert_eq!(s.send(Kind::Up { button: Button::BACK }), Verdict::Pass);
}

// ---- mappings ----

#[test]
fn press_holds_keys_until_release() {
    let mut s = Sim::mapped(&map("back", "press = \"key cmd+w\""));
    s.press("back");
    assert_eq!(s.take(), "+cmd+w");
    s.wait(900);
    assert_eq!(s.take(), "");
    s.release("back");
    assert_eq!(s.take(), "-cmd+w");
}

#[test]
fn repeat_starts_after_the_delay() {
    let mut s = Sim::mapped(&map("back", "press = \"volume-up\"\nrepeat = true"));
    s.press("back");
    s.wait(420);
    s.release("back");
    s.wait(500);
    assert_eq!(s.take(), "volume-up volume-up volume-up volume-up");
    let mut s = Sim::mapped(&map("back", "press = \"key a\"\nrepeat = true"));
    s.press("back");
    s.wait(360);
    s.release("back");
    assert_eq!(s.take(), "+a ~a ~a -a");
}

#[test]
fn button_to_button_changes_the_event_and_its_drags() {
    let mut s = Sim::mapped(&map("back", "press = \"button middle\""));
    assert_eq!(s.press("back"), Verdict::Button(Button::MIDDLE));
    assert!(s.e.needs_motion());
    assert_eq!(s.moves(3.0, 0.0, Some("back")), Verdict::Drag(Button::MIDDLE));
    assert_eq!(s.release("back"), Verdict::Button(Button::MIDDLE));
    assert_eq!(s.take(), "+middle -middle");
}

#[test]
fn short_and_long_press() {
    let m = map("back", "click = \"mute\"\nlong = \"play-pause\"");
    let mut s = Sim::mapped(&m);
    s.click("back");
    assert_eq!(s.take(), "mute");
    s.press("back");
    s.wait(499);
    assert_eq!(s.take(), "");
    s.wait(2);
    assert_eq!(s.take(), "play-pause");
    s.release("back");
    assert_eq!(s.take(), "");
    // Even if the timer is late, the time of the release decides.
    s.press("back");
    s.t += 800 * MS;
    s.release("back");
    assert_eq!(s.take(), "play-pause");
}

#[test]
fn long_press_only_keeps_the_normal_click_and_drag() {
    let mut s = Sim::mapped(&map("middle", "long = \"mute\""));
    s.click("middle");
    assert_eq!(s.take(), "+middle -middle");
    s.press("middle");
    assert_eq!(s.moves(4.0, 0.0, Some("middle")), Verdict::Move);
    assert_eq!(s.take(), "");
    assert_eq!(s.moves(6.0, 0.0, Some("middle")), Verdict::Pass);
    assert_eq!(s.take(), "+middle");
    s.wait(900);
    s.release("middle");
    assert_eq!(s.take(), "-middle");
}

#[test]
fn swipes_in_four_directions() {
    let m = map(
        "back",
        "click = \"mute\"\nswipe-up = \"show-desktop\"\nswipe-down = \"app-expose\"\nswipe-left = \"space-left\"\nswipe-right = \"space-right\"",
    );
    for (dx, dy, want) in [
        (0.0, -9.0, "show-desktop"),
        (0.0, 9.0, "app-expose"),
        (-9.0, 2.0, "space-left"),
        (9.0, -2.0, "space-right"),
    ] {
        let mut s = Sim::mapped(&m);
        s.press("back");
        for _ in 0..20 {
            s.moves(dx, dy, Some("back"));
        }
        s.release("back");
        assert_eq!(s.take(), want);
    }
    // Too short to be a swipe: still a click.
    let mut s = Sim::mapped(&m);
    s.press("back");
    s.moves(20.0, 0.0, Some("back"));
    s.release("back");
    assert_eq!(s.take(), "mute");
    // A diagonal is not guessed.
    s.press("back");
    s.moves(80.0, 78.0, Some("back"));
    assert_eq!(s.take(), "");
}

#[test]
fn a_swipe_can_hold_the_pointer() {
    let mut s = Sim::mapped(&format!(
        "buttons.swipe-locks-pointer = true\n{}",
        map("back", "swipe-left = \"space-left\"")
    ));
    s.press("back");
    assert_eq!(s.moves(-10.0, 0.0, Some("back")), Verdict::Drop);
    assert_eq!(s.take(), "warp 100 100");
}

#[test]
fn chords() {
    let m = map("left+right", "press = \"mission-control\"");
    // Together, in either order.
    for order in [["left", "right"], ["right", "left"]] {
        let mut s = Sim::mapped(&m);
        s.press(order[0]);
        s.wait(40);
        s.press(order[1]);
        s.release(order[1]);
        s.release(order[0]);
        assert_eq!(s.take(), "mission-control");
    }
    // One alone is delayed, but complete.
    let mut s = Sim::mapped(&m);
    s.press("left");
    assert_eq!(s.take(), "");
    s.wait(81);
    assert_eq!(s.take(), "+left");
    s.release("left");
    assert_eq!(s.take(), "-left");
    s.press("left");
    s.wait(20);
    s.release("left");
    assert_eq!(s.take(), "+left -left");
    // Too far apart is not a chord.
    s.press("left");
    s.wait(200);
    s.press("right");
    s.wait(100);
    s.release("right");
    s.release("left");
    assert_eq!(s.take(), "+left +right -right -left");
}

#[test]
fn an_unfinished_larger_chord_returns_all_buttons() {
    let mut s = Sim::mapped(&map("left+middle+right", "press = \"mute\""));
    s.press("left");
    s.press("right");
    s.wait(100);
    assert_eq!(s.take(), "+left +right");
    s.release("left");
    s.release("right");
    s.take();
    s.press("left");
    s.press("right");
    s.wait(10);
    s.release("left");
    s.wait(10);
    s.release("right");
    assert_eq!(s.take(), "+right +left -left -right");
}

#[test]
fn hold_one_button_and_press_another() {
    let m = map("hold back > middle", "press = \"mute\"") + &map("back", "press = \"space-left\"");
    let mut s = Sim::mapped(&m);
    s.press("back");
    s.wait(300);
    s.click("middle");
    s.click("middle");
    s.release("back");
    assert_eq!(s.take(), "mute mute");
    s.click("back");
    assert_eq!(s.take(), "space-left");
    s.click("middle");
    assert_eq!(s.take(), "+middle -middle");
}

#[test]
fn button_plus_wheel() {
    let m = map("hold right > wheel-up", "action = \"volume-up\"")
        + &map("hold right > wheel-down", "action = \"volume-down\"");
    let mut s = Sim::mapped(&m);
    s.press("right");
    s.wheel(1.0);
    s.wheel(1.0);
    s.wheel(-1.0);
    s.release("right");
    assert_eq!(s.take(), "volume-up volume-up volume-down");
    // Unused, the right button is a normal click.
    s.click("right");
    assert_eq!(s.take(), "+right -right");
    assert_eq!(s.wheel(1.0), Verdict::Pass);
}

#[test]
fn the_left_button_is_never_kept_for_a_wheel_mapping() {
    let mut s = Sim::mapped(&map("hold left > wheel-up", "action = \"volume-up\""));
    assert_eq!(s.press("left"), Verdict::Pass);
    s.wheel(1.0);
    s.release("left");
    assert_eq!(s.take(), "+left volume-up -left");
}

#[test]
fn modifiers_have_to_match_exactly() {
    let mut s = Sim::mapped(&map("cmd+back", "press = \"mute\""));
    s.click("back");
    s.mods = Mods::CMD.with(Mods::SHIFT);
    s.click("back");
    assert_eq!(s.take(), "+back -back +back -back");
    s.mods = Mods::CMD;
    s.press("back");
    s.mods = Mods::NONE;
    s.release("back");
    assert_eq!(s.take(), "mute");
}

#[test]
fn slow_actions_are_not_repeated_by_every_notch() {
    let mut s = Sim::mapped(&map("ctrl+wheel-up", "action = \"space-left\""));
    s.mods = Mods::CTRL;
    for _ in 0..10 {
        s.wheel(1.0);
    }
    assert_eq!(s.take().matches("space-left").count(), 2);
}

#[test]
fn high_resolution_steps_add_up_to_one_action() {
    let mut s = Sim::mapped(&map("wheel-up", "action = \"volume-up\""));
    for _ in 0..24 {
        s.wheel(0.125);
    }
    assert_eq!(s.take().matches("volume-up").count(), 3);
}

#[test]
fn wheel_mappings_follow_the_finger_despite_natural_scrolling() {
    let mut s = Sim::mapped(&map("wheel-up", "action = \"mute\""));
    let w = WheelInput { flipped: true, ..notch(-1.0, 0.0) };
    s.send(Kind::Wheel(w));
    assert_eq!(s.take(), "mute");
}

#[test]
fn hardware_controls_work_like_buttons() {
    let mut s = Sim::mapped(
        &(map("control-0x00c3", "press = \"button back\"")
            + &map("control-0x00c4", "click = \"mute\"\nswipe-up = \"show-desktop\"")),
    );
    s.click("control-0x00c3");
    s.click("control-0x00c4");
    assert_eq!(s.take(), "+back -back mute");
}

// ---- swap, back/forward ----

#[test]
fn swapped_buttons() {
    let mut s = Sim::mapped("buttons.swap-left-right = true");
    assert_eq!(s.press("left"), Verdict::Button(Button::RIGHT));
    assert_eq!(s.moves(1.0, 0.0, Some("left")), Verdict::Drag(Button::RIGHT));
    s.release("left");
    s.click("right");
    assert_eq!(s.take(), "+right -right +left -left");
}

#[test]
fn back_and_forward_become_swipes_only_where_needed() {
    let mut s = Sim::mapped("buttons.back-forward = \"both\"");
    let app = |id: &str| Context {
        app: Some(Arc::new(crate::types::AppInfo { bundle_id: id.into(), ..Default::default() })),
        ..Default::default()
    };
    s.e.set_context(app("com.apple.Safari"));
    s.click("back");
    s.click("forward");
    s.click("middle");
    assert_eq!(s.take(), "<swipe swipe> +middle -middle");
    s.e.set_context(app("com.google.Chrome"));
    s.click("back");
    assert_eq!(s.take(), "+back -back");
}

// ---- debounce ----

#[test]
fn fast_debounce_swallows_a_second_click() {
    let mut s = Sim::mapped("buttons.debounce-ms = 40");
    s.press("left");
    s.wait(50);
    s.release("left");
    s.wait(8);
    s.press("left");
    s.wait(8);
    s.release("left");
    assert_eq!(s.take(), "+left -left");
    s.wait(60);
    s.press_n("left", 2);
    s.release("left");
    assert_eq!(s.take(), "+left -left");
}

#[test]
fn steady_debounce_keeps_a_drag_together() {
    let mut s = Sim::mapped("buttons.debounce-ms = 40\nbuttons.debounce-mode = \"steady\"");
    s.press("left");
    s.wait(300);
    s.release("left");
    s.wait(10);
    s.press("left");
    s.wait(300);
    assert_eq!(s.take(), "+left");
    s.release("left");
    assert_eq!(s.take(), "");
    assert!(!s.e.buttons_idle());
    s.wait(41);
    assert_eq!(s.take(), "-left");
    assert!(s.e.buttons_idle());
}

#[test]
fn debounce_can_be_limited_to_some_buttons() {
    let mut s = Sim::mapped("buttons.debounce-ms = 40\nbuttons.debounce-buttons = [\"left\"]");
    for b in ["middle", "left"] {
        s.press(b);
        s.release(b);
        s.wait(5);
        s.press(b);
        s.release(b);
    }
    assert_eq!(s.take(), "+middle -middle +middle -middle +left -left");
}

// ---- scrolling ----

#[test]
fn reverse_changes_the_mouse_but_not_the_trackpad() {
    let mut s = Sim::new("[[rule]]\nwhen.device = { kind = \"mouse\" }\nscroll.vertical.reverse = true");
    let Verdict::Scroll(o) = s.wheel(1.0) else { panic!() };
    assert_eq!((o.vertical.lines, o.vertical.points, o.continuous), (-1, -10, false));
    s.device = Some(PAD);
    let gesture = WheelInput { continuous: true, gesture: true, ..notch(1.0, 0.0) };
    assert_eq!(s.send(Kind::Wheel(gesture)), Verdict::Pass);
    // Nor when the sender is unknown.
    s.device = None;
    assert_eq!(s.send(Kind::Wheel(gesture)), Verdict::Pass);
}

#[test]
fn a_trackpad_rule_keeps_the_gesture_in_place() {
    let mut s = Sim::new(
        "[[rule]]\nwhen.device = { kind = \"trackpad\" }\nscroll.vertical = { reverse = true, speed = 2.0, smooth = \"smooth\" }",
    );
    s.device = Some(PAD);
    let gesture = WheelInput { continuous: true, gesture: true, ..notch(1.0, 0.0) };
    let Verdict::Scroll(o) = s.send(Kind::Wheel(gesture)) else { panic!() };
    assert_eq!((o.vertical.points, o.phase), (-20, None));
    assert!(!s.e.needs_frames());
}

#[test]
fn fixed_distance_ignores_system_acceleration() {
    let mut s = Sim::mapped("scroll.vertical.distance = \"3 lines\"");
    for lines in [1.0, 9.0, 40.0] {
        let w = WheelInput {
            vertical: AxisDelta { notches: 1.0, lines, whole: lines, points: lines * 10.0 },
            ..Default::default()
        };
        let Verdict::Scroll(o) = s.send(Kind::Wheel(w)) else { panic!() };
        assert_eq!((o.vertical.lines, o.vertical.points), (3, 30));
    }
    let mut s = Sim::mapped("scroll.vertical.distance = \"40 px\"\nscroll.vertical.speed = 0.5");
    let Verdict::Scroll(o) = s.wheel(-1.0) else { panic!() };
    assert_eq!((o.vertical.points, o.continuous), (-20, true));
}

#[test]
fn slow_speeds_do_not_lose_notches() {
    let mut s = Sim::mapped("scroll.vertical.speed = 0.25");
    let lines: i64 = (0..40)
        .map(|_| match s.wheel(1.0) {
            Verdict::Scroll(o) => o.vertical.lines,
            _ => 0,
        })
        .sum();
    assert_eq!(lines, 10);
}

#[test]
fn smooth_scrolling_follows_what_macos_reports() {
    let far = |lines: f64, hz: u64, settings: &str| {
        let mut s = Sim::mapped(&format!("scroll.vertical = {{ smooth = \"smooth\", {settings} }}"));
        s.t += SEC;
        assert_eq!(s.send(Kind::Wheel(notch(lines, 0.0))), Verdict::Drop);
        assert!(s.e.needs_frames());
        for _ in 0..hz * 3 {
            s.t += SEC / hz;
            s.e.on_frame(s.t);
            s.drain();
        }
        assert!(!s.e.needs_frames());
        s.scrolled()
    };
    let one = far(1.0, 120, "");
    // A fast notch goes much farther than a slow one, at any refresh rate.
    assert!(far(5.0, 120, "") > one * 8);
    assert!((far(5.0, 60, "") - far(5.0, 120, "")).abs() <= 1);
    assert_eq!(far(1.0, 120, "reverse = true"), -one);
    // Every number changes something.
    let with = |r: f64, v: f64, a: f64, i: f64| {
        let feel = format!("feel = {{ response = {r}, speed = {v}, acceleration = {a}, inertia = {i} }}");
        far(3.0, 120, &feel)
    };
    let base = with(0.5, 1.0, 1.0, 0.7);
    assert!(with(1.5, 1.0, 1.0, 0.7) > base && with(0.5, 2.0, 1.0, 0.7) > base);
    assert!(with(0.5, 1.0, 3.0, 0.7) > base && with(0.5, 1.0, 1.0, 1.5) > base);
}

#[test]
fn elastic_scrolling_is_a_touch_and_then_momentum() {
    let mut s = Sim::mapped("scroll.vertical.smooth = \"ease-in-out\"");
    let run = |s: &mut Sim, frames: usize| {
        let mut phases = vec![];
        for _ in 0..frames {
            s.t += 8 * MS;
            s.e.on_frame(s.t);
            let mut fx = vec![];
            s.e.take_effects(&mut fx);
            phases.extend(fx.iter().filter_map(|f| match f {
                Effect::Scroll(s) => s.phase.map(|p| (s.momentum, p)),
                _ => None,
            }));
        }
        phases.dedup();
        phases
    };
    use Phase::{Began, Changed, Ended};
    let touch = [(false, Began), (false, Changed), (false, Ended)];
    let momentum = [(true, Began), (true, Changed), (true, Ended)];
    s.wheel(3.0);
    assert_eq!(run(&mut s, 200), [touch, momentum].concat());
    assert!(!s.e.needs_frames());
    // A notch while the page still runs ends the momentum first.
    s.wheel(3.0);
    run(&mut s, 10);
    s.wheel(3.0);
    assert_eq!(run(&mut s, 200), [&momentum[2..], &touch, &momentum].concat());
}

#[test]
fn a_click_or_another_window_stops_the_glide() {
    let mut s = Sim::mapped("scroll.vertical.smooth = \"smooth\"");
    s.wheel(1.0);
    s.frames(3);
    s.press("left");
    assert!(!s.e.needs_frames());
    s.release("left");
    s.wheel(1.0);
    let app = Some(Arc::new(crate::types::AppInfo::default()));
    s.e.set_context(Context { app, ..Default::default() });
    assert!(!s.e.needs_frames());
}

/// A slow notch as macOS reports it: one whole line, but only a tenth of it in the exact value.
const SLOW: AxisDelta = AxisDelta { notches: 1.0, lines: 0.1, whole: 1.0, points: 1.0 };

fn vertical(d: AxisDelta) -> Kind {
    Kind::Wheel(WheelInput { vertical: d, ..Default::default() })
}

fn sideways(d: AxisDelta) -> Kind {
    Kind::Wheel(WheelInput { horizontal: d, ..Default::default() })
}

/// The pixels (vertical, horizontal) of everything that is still to come, with the phases.
fn glide(s: &mut Sim) -> ((i64, i64), Vec<(bool, Phase)>) {
    let (mut sum, mut phases) = ((0, 0), vec![]);
    for _ in 0..500 {
        s.t += 8 * MS;
        s.e.on_frame(s.t);
        let mut fx = vec![];
        s.e.take_effects(&mut fx);
        for f in fx {
            let Effect::Scroll(o) = f else { panic!("{f:?}") };
            sum = (sum.0 + o.vertical.points, sum.1 + o.horizontal.points);
            phases.extend(o.phase.map(|p| (o.momentum, p)));
        }
    }
    assert!(!s.e.needs_frames());
    phases.dedup();
    (sum, phases)
}

#[test]
fn turning_the_wheel_sideways_ends_the_glide_of_the_other_axis() {
    const V: &str = "scroll.vertical.smooth = \"smooth\"";
    const H: &str = "scroll.horizontal.smooth = \"smooth\"";
    let wheel = |s: &mut Sim, k: Kind| {
        s.t += 25 * MS;
        s.send(k);
    };
    for (first, second) in [(vertical as fn(_) -> _, sideways as fn(_) -> _), (sideways, vertical)] {
        let mut s = Sim::mapped(&format!("{V}\n{H}"));
        (0..4).for_each(|_| wheel(&mut s, first(notch(3.0, 0.0).vertical)));
        s.frames(3);
        wheel(&mut s, second(SLOW));
        s.log.clear();
        let ((v, h), phases) = glide(&mut s);
        let (old, new) = if first(SLOW) == vertical(SLOW) { (v, h) } else { (h, v) };
        assert!(old == 0 && new > 50, "{old} {new}");
        assert_eq!(phases.last(), Some(&(true, Phase::Ended)));
    }
    // The other axis does not have to be smooth for that, and apps hear of the end.
    let mut s = Sim::mapped(V);
    wheel(&mut s, vertical(SLOW));
    s.frames(3);
    s.t += 25 * MS;
    assert_eq!(s.send(sideways(SLOW)), Verdict::Pass);
    assert_eq!(s.take().split(' ').rev().take(3).collect::<Vec<_>>(), ["0", "0", "scroll"]);
    assert_eq!(glide(&mut s), ((0, 0), vec![]));
    // A wheel that reports both at once moves both.
    let mut s = Sim::mapped(&format!("{V}\n{H}"));
    wheel(&mut s, Kind::Wheel(notch(2.0, 2.0)));
    let ((v, h), _) = glide(&mut s);
    assert!(v > 50 && v == h);
}

/// AppKit turns the wheel sideways while Shift is down, but not if an event counts in pixels. mou has to do it then.
#[test]
fn shift_scrolls_sideways_in_every_way_of_scrolling() {
    let mut s = Sim::mapped("scroll.vertical = { smooth = \"ease-in-out\", reverse = true }");
    s.mods = Mods::SHIFT;
    assert_eq!(s.send(vertical(SLOW)), Verdict::Drop);
    let ((v, h), _) = glide(&mut s);
    assert!(v == 0 && h < -50, "{v} {h}");
    let out = |rule: &str, mods: Mods, kind: Kind| {
        let mut s = Sim::mapped(rule);
        s.mods = mods;
        match s.send(kind) {
            Verdict::Scroll(o) => (o.vertical.points, o.horizontal.points),
            v => panic!("{v:?}"),
        }
    };
    let pixels = "scroll.vertical.distance = \"60px\"";
    assert_eq!(out(pixels, Mods::SHIFT, vertical(SLOW)), (0, 60));
    assert_eq!(out(pixels, Mods::SHIFT.with(Mods::CMD), vertical(SLOW)), (0, 60));
    assert_eq!(out(pixels, Mods::CMD, vertical(SLOW)), (60, 0));
    // Lines stay as they are, or AppKit would have nothing to turn.
    assert_eq!(out("scroll.vertical.distance = \"3 lines\"", Mods::SHIFT, vertical(SLOW)), (30, 0));
    // Shift has another job here, or none.
    for job in ["ignore", "speed 1"] {
        let rule = format!("{pixels}\nscroll.modifiers.shift = \"{job}\"");
        assert_eq!(out(&rule, Mods::SHIFT, vertical(SLOW)), (60, 0));
    }
    // AppKit leaves events in pixels alone, and so does mou.
    let Kind::Wheel(w) = vertical(AxisDelta { points: 32.0, ..Default::default() }) else { panic!() };
    let precise = Kind::Wheel(WheelInput { continuous: true, ..w });
    assert_eq!(out(pixels, Mods::SHIFT, precise), (60, 0));
}

#[test]
fn smooth_scrolling_uses_what_there_is_when_whole_lines_are_missing() {
    let far = |d: AxisDelta| {
        let mut s = Sim::mapped("scroll.vertical.smooth = \"ease-in-out\"");
        s.send(vertical(d));
        glide(&mut s).0.0
    };
    let one = far(SLOW);
    assert_eq!(far(AxisDelta { whole: 0.0, ..SLOW }), one);
    assert_eq!(far(AxisDelta { lines: -1.0, ..Default::default() }), -one);
    assert_eq!(far(AxisDelta { points: 10.0, ..Default::default() }), one);
}

#[test]
fn small_steps_of_a_fine_wheel_do_not_race() {
    // Eight steps for a notch. macOS takes each for a whole notch and accelerates it when many come.
    let step = |macos: f64, raw: f64| {
        AxisDelta { notches: raw, lines: macos, whole: macos, points: macos * 10.0 }.in_steps(8.0)
    };
    assert_eq!(step(14.0, 1.0).whole, 1.0 / 8.0);
    assert_eq!(step(14.0, 1.0).lines, 14.0 / 8.0);
    assert_eq!(step(-14.0, -1.0).whole, -1.0 / 8.0);
    // Several steps in one event are a fast turn, and never count less than what the wheel said.
    assert!(step(16.0, 8.0).whole > 1.5 && step(1.0, 8.0).whole == 1.0);
    // Without a word from the hardware, macOS is all there is.
    assert_eq!(step(3.0, 0.0).whole, 3.0 / 8.0);
    let far = |macos: f64, steps: u64| {
        let mut s = Sim::mapped("scroll.vertical.smooth = \"ease-in-out\"");
        let d = if steps == 1 { notch(1.0, 0.0).vertical } else { step(macos, 1.0) };
        let mut sum = 0;
        for i in 0..5 * steps {
            s.t = SEC + i * 100 * MS / steps;
            s.send(vertical(d));
            if i % (steps / 8).max(1) == 0 {
                s.e.on_frame(s.t);
                s.drain();
            }
        }
        sum += s.scrolled();
        sum + glide(&mut s).0.0
    };
    let plain = far(1.0, 1);
    for macos in [1.0, 3.0, 14.0] {
        let fine = far(macos, 8);
        assert!(fine < plain * 2 && fine * 2 > plain, "{fine} instead of {plain}");
    }
}

#[test]
fn a_slow_notch_keeps_its_whole_line() {
    let mut s = Sim::mapped("scroll.vertical.reverse = true");
    for _ in 0..3 {
        let Verdict::Scroll(o) = s.send(vertical(SLOW)) else { panic!() };
        assert_eq!((o.vertical.lines, o.vertical.points, o.vertical.exact), (-1, -1, -0.1));
        s.t += 300 * MS;
    }
}

#[test]
fn modifier_keys_change_the_wheel() {
    let mut s = Sim::mapped(
        "scroll.modifiers = { shift = \"switch-axis\", option = \"speed 3\", cmd = \"zoom\", ctrl = \"pinch\" }",
    );
    s.mods = Mods::SHIFT;
    let Verdict::Scroll(o) = s.wheel(1.0) else { panic!() };
    assert_eq!((o.vertical.lines, o.horizontal.lines, o.mods), (0, 1, Mods::NONE));
    s.mods = Mods::OPTION;
    let Verdict::Scroll(o) = s.wheel(1.0) else { panic!() };
    assert_eq!((o.vertical.lines, o.mods), (3, Mods::NONE));
    s.mods = Mods::OPTION.with(Mods::SHIFT);
    let Verdict::Scroll(o) = s.wheel(1.0) else { panic!() };
    assert_eq!(o.horizontal.lines, 3);
    s.mods = Mods::CMD;
    s.wheel(1.0);
    s.wheel(-1.0);
    assert_eq!(s.take(), "+cmd+equal -cmd+equal +cmd+minus -cmd+minus");
    s.mods = Mods::CTRL;
    s.wheel(1.0);
    s.wheel(1.0);
    s.wait(300);
    assert_eq!(s.take(), "pinch Began 0.00 pinch Changed 0.12 pinch Ended 0.00");
    s.wheel(1.0);
    s.mods = Mods::NONE;
    s.send(Kind::Mods);
    assert!(s.take().ends_with("pinch Ended 0.00"));
}

#[test]
fn an_unknown_sender_is_the_only_mouse() {
    let mut s = Sim::new("[[rule]]\nwhen.device = { kind = \"mouse\" }\nscroll.vertical.reverse = true");
    s.device = None;
    assert!(matches!(s.wheel(1.0), Verdict::Scroll(_)));
    s.e.device_added(OTHER, info(DeviceKind::Mouse, 3));
    assert_eq!(s.wheel(1.0), Verdict::Pass);
}

#[test]
fn an_unknown_sender_uses_the_last_active_mouse_not_trackpad() {
    let mut s = Sim::new(
        "[[rule]]\nwhen.device = { kind = \"mouse\" }\nscroll.vertical.reverse = true\nbuttons.back-forward = \"both\"\n[[rule]]\nwhen.device = { kind = \"mouse\", product = 3 }\nbuttons.back-forward = \"off\"",
    );
    s.e.device_added(OTHER, info(DeviceKind::Mouse, 3));
    s.e.set_context(Context {
        app: Some(Arc::new(crate::types::AppInfo {
            bundle_id: "com.apple.Safari".into(),
            ..Default::default()
        })),
        ..Default::default()
    });
    // No mouse has spoken yet, so an unknown sender with two mice stays untouched.
    s.device = None;
    assert_eq!(s.press("back"), Verdict::Pass);
    assert_eq!(s.release("back"), Verdict::Pass);
    assert_eq!(s.take(), "+back -back");

    // MOUSE sends a scroll event, becoming the last active mouse.
    s.device = Some(MOUSE);
    assert!(matches!(s.wheel(1.0), Verdict::Scroll(_)));
    // Trackpad activity must not overwrite the last active mouse.
    s.device = Some(PAD);
    assert_eq!(
        s.send(Kind::Wheel(WheelInput {
            gesture: true,
            continuous: true,
            vertical: AxisDelta { points: 10.0, ..Default::default() },
            ..Default::default()
        })),
        Verdict::Pass
    );

    // Unknown-sender trackpad-like events must never receive mouse rules.
    s.device = None;
    assert_eq!(
        s.send(Kind::Wheel(WheelInput {
            gesture: true,
            continuous: true,
            vertical: AxisDelta { points: 10.0, ..Default::default() },
            ..Default::default()
        })),
        Verdict::Pass
    );
    assert_eq!(
        s.send(Kind::Wheel(WheelInput {
            continuous: true,
            vertical: AxisDelta { points: 10.0, ..Default::default() },
            ..Default::default()
        })),
        Verdict::Pass
    );
    assert_eq!(s.press("left"), Verdict::Pass);
    assert_eq!(s.release("left"), Verdict::Pass);
    assert_eq!(s.take(), "+left -left");

    // Unknown-sender side buttons belong to the last active mouse (MOUSE -> swipe).
    assert_eq!(s.press("back"), Verdict::Drop);
    assert_eq!(s.release("back"), Verdict::Drop);
    assert_eq!(s.take(), "<swipe");
    assert_eq!(s.press("forward"), Verdict::Drop);
    assert_eq!(s.release("forward"), Verdict::Drop);
    assert_eq!(s.take(), "swipe>");

    // Switching active mouse to OTHER switches the fallback too.
    s.device = Some(OTHER);
    assert!(matches!(s.wheel(1.0), Verdict::Scroll(_)));
    s.device = None;
    assert_eq!(s.press("back"), Verdict::Pass);
    assert_eq!(s.release("back"), Verdict::Pass);
    assert_eq!(s.take(), "+back -back");

    // Unplugging OTHER clears last_mouse; with only MOUSE left, fallback picks MOUSE again.
    s.e.device_removed(s.t, OTHER);
    assert_eq!(s.press("back"), Verdict::Drop);
    assert_eq!(s.release("back"), Verdict::Drop);
    assert_eq!(s.take(), "<swipe");
}

// ---- movement ----

#[test]
fn movement_scrolls_while_a_button_is_held() {
    let mut s = Sim::mapped("pointer.move-to-scroll = \"back\"");
    s.press("back");
    assert_eq!(s.moves(0.0, 12.0, Some("back")), Verdict::Drop);
    assert_eq!(s.take(), "scroll -12 0 warp 100 100");
    s.release("back");
    assert_eq!(s.take(), "");
    assert_eq!(s.moves(0.0, 12.0, None), Verdict::Pass);
    s.click("back");
    assert_eq!(s.take(), "+back -back");
}

#[test]
fn movement_always_scrolls_only_for_its_device() {
    let mut s = Sim::new(
        "[[rule]]\nwhen.device = { product = 1 }\npointer = { move-to-scroll = \"always\", move-to-scroll-speed = 2.0, move-to-scroll-reverse = true }",
    );
    assert!(s.e.needs_motion());
    assert_eq!(s.moves(3.0, 0.0, None), Verdict::Drop);
    assert_eq!(s.take(), "scroll 0 6 warp 100 100");
    s.device = Some(PAD);
    assert_eq!(s.moves(3.0, 0.0, None), Verdict::Pass);
}

#[test]
fn auto_scroll_while_held() {
    let mut s = Sim::mapped("buttons.auto-scroll = { enabled = true }");
    s.press("middle");
    assert_eq!(s.take(), "mark true");
    s.moves(0.0, 60.0, Some("middle"));
    s.frames(60);
    assert!(s.scrolled() < -200);
    s.release("middle");
    assert_eq!(s.take(), "mark false");
    assert!(!s.e.needs_frames() && !s.e.needs_motion());
    // Without movement it is a middle click, so links still open.
    s.click("middle");
    assert_eq!(s.take(), "mark true mark false +middle -middle");
}

#[test]
fn auto_scroll_by_click_spares_links() {
    let mut s = Sim::mapped("buttons.auto-scroll = { enabled = true, mode = \"toggle\" }");
    s.click("middle");
    assert!(s.take().ends_with("ask"));
    assert!(!s.e.buttons_idle());
    s.e.pressable(1, true);
    s.drain();
    assert_eq!(s.take(), "+middle -middle");
    assert!(s.e.buttons_idle());
    s.click("middle");
    s.e.pressable(2, false);
    s.drain();
    assert!(s.take().ends_with("mark true"));
    assert!(!s.e.buttons_idle());
    s.moves(0.0, -80.0, None);
    s.frames(20);
    assert!(s.scrolled() > 0);
    // Any click ends it, and only that.
    s.click("left");
    assert_eq!(s.take(), "mark false");
    assert!(s.e.buttons_idle());
    s.click("left");
    assert_eq!(s.take(), "+left -left");
    // A late answer to an old question changes nothing.
    s.e.pressable(2, true);
    s.drain();
    assert_eq!(s.take(), "");
}

// ---- nothing may stay pressed ----

#[test]
fn a_config_change_does_not_break_a_held_button() {
    let mut s = Sim::mapped(&map("back", "press = \"key cmd+w\""));
    s.press("back");
    s.e.set_config(Arc::new(Config::default()));
    s.release("back");
    assert_eq!(s.take(), "+cmd+w -cmd+w");
    s.press("back");
    s.e.set_config(Arc::new(parse(&format!("[[rule]]\n{}", map("back", "press = \"mute\""))).unwrap()));
    s.release("back");
    assert_eq!(s.take(), "+back -back");
}

#[test]
fn unplugging_releases_what_was_held() {
    for (config, down, up) in [
        (String::new(), "+left", "-left"),
        ("[[rule]]\nbuttons.swap-left-right = true".into(), "+right", "-right"),
        (format!("[[rule]]\n{}", map("cmd+left", "press = \"key shift\"")), "+shift", "-shift"),
    ] {
        let mut s = Sim::new(&config);
        if down == "+shift" {
            s.mods = Mods::CMD;
        }
        s.press("left");
        assert_eq!(s.take(), down);
        s.e.device_removed(s.t, MOUSE);
        s.drain();
        assert_eq!(s.take(), up);
        assert!(s.down.values().all(|n| *n == 0));
    }
}

#[test]
fn unplugging_and_plugging_in_again() {
    let mut s = Sim::new("[[rule]]\nwhen.device = { product = 1 }\nscroll.vertical.reverse = true");
    s.e.device_removed(s.t, MOUSE);
    s.device = Some(DeviceId(9));
    s.e.device_added(DeviceId(9), info(DeviceKind::Mouse, 1));
    assert!(matches!(s.wheel(1.0), Verdict::Scroll(_)));
    // A device of another model does not inherit anything.
    s.e.device_added(OTHER, info(DeviceKind::Mouse, 3));
    s.device = Some(OTHER);
    assert_eq!(s.wheel(1.0), Verdict::Pass);
}

#[test]
fn pausing_releases_keys_but_leaves_real_presses_to_the_system() {
    let mut s = Sim::mapped(&map("back", "press = \"key cmd+w\""));
    s.press("back");
    s.press("left");
    s.take();
    s.e.release_all(s.t, Release::Stop);
    s.drain();
    assert_eq!(s.take(), "-cmd+w");
    s.release("left");
    assert_eq!(s.take(), "-left");
}

#[test]
fn a_lost_release_is_repaired_by_the_next_press() {
    let mut s = Sim::mapped(&map("back", "press = \"key a\""));
    s.press("back");
    s.press("back");
    s.release("back");
    assert_eq!(s.take(), "+a -a +a -a");
}

#[test]
fn a_release_from_an_unnamed_device_finds_its_press() {
    let mut s = Sim::mapped(&map("back", "press = \"key a\""));
    s.press("back");
    s.device = None;
    s.release("back");
    assert_eq!(s.take(), "+a -a");
}

#[test]
fn two_mice_do_not_mix() {
    let mut s = Sim::mapped(&map("left+right", "press = \"mute\""));
    s.e.device_added(OTHER, info(DeviceKind::Mouse, 3));
    s.press("left");
    s.device = Some(OTHER);
    s.press("right");
    s.wait(100);
    s.release("right");
    s.device = Some(MOUSE);
    s.release("left");
    assert_eq!(s.take(), "+left +right -right -left");
}

/// Random input, random configuration changes, random unplugging: afterwards nothing may be held.
#[test]
fn presses_and_releases_always_balance() {
    let configs: Vec<Arc<Config>> = [
        String::new(),
        "[[rule]]\nbuttons = { swap-left-right = true, debounce-ms = 30 }".into(),
        "[[rule]]\nbuttons = { debounce-ms = 30, debounce-mode = \"steady\", auto-scroll = { enabled = true, mode = \"both\" } }".into(),
        format!(
            "[[rule]]\npointer.move-to-scroll = \"forward\"\n{}{}{}{}{}{}",
            map("back", "click = \"key cmd+w\"\nlong = \"button middle\"\nswipe-left = \"mute\""),
            map("left+right", "press = \"key a\"\nrepeat = true"),
            map("hold right > wheel-up", "action = \"key b\""),
            map("hold back > middle", "press = \"button left\""),
            map("middle", "press = \"key shift\""),
            map("cmd+left", "press = \"button right\""),
        ),
        format!(
            "[[rule]]\nbuttons.debounce-ms = 20\n{}{}{}",
            map("left+middle+right", "click = \"mute\""),
            map("back", "press = \"button left\"\nrepeat = true"),
            map("hold back+forward > right", "press = \"key c\"\nrepeat = true"),
        ),
        format!(
            "[[rule]]\n{}{}{}{}{}{}",
            map("middle", "drag = \"spaces\"\ndouble = \"drag-lock\""),
            map("back", "click = \"drag-lock\"\nlong = \"slow-pointer\""),
            map("forward", "press = \"slow-pointer\""),
            map("hold right > wheel-up", "action = \"next-app\""),
            map("wheel-up", "action = \"next-app\""),
            map("cmd+back", "double = \"copy\"\ndrag = \"spaces\""),
        ),
    ]
    .iter()
    .map(|c| Arc::new(parse(c).unwrap()))
    .collect();

    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) % n
    };
    const NAMES: [&str; 5] = ["left", "right", "middle", "back", "forward"];
    for round in 0..3000 {
        let mut s = Sim::new("");
        s.e.device_added(OTHER, info(DeviceKind::Mouse, 3));
        s.e.set_config(configs[random(6) as usize].clone());
        let mut physical: Vec<(DeviceId, &str)> = vec![];
        let mut plugged = [true, true];
        for _ in 0..60 {
            let which = random(2) as usize;
            let device = [MOUSE, OTHER][which];
            s.device = Some(device);
            s.mods = Mods([0, 0, 0, 1][random(4) as usize]);
            let button = NAMES[random(5) as usize];
            match random(12) {
                0..=3 if plugged[which] && !physical.contains(&(device, button)) => {
                    s.press(button);
                    physical.push((device, button));
                }
                4..=7 if !physical.is_empty() => {
                    let (d, b) = physical.swap_remove(random(physical.len() as u64) as usize);
                    // Sometimes the release does not say where it comes from.
                    let unique = physical.iter().filter(|p| p.1 == b).count() == 0;
                    s.device = if unique && random(5) == 0 { None } else { Some(d) };
                    s.release(b);
                }
                8 => {
                    let drag = physical.first().map(|p| p.1);
                    s.moves(random(60) as f64 - 30.0, random(60) as f64 - 30.0, drag);
                }
                9 => {
                    s.wheel(1.0);
                }
                10 => s.e.set_config(configs[random(6) as usize].clone()),
                11 if random(4) == 0 => {
                    if plugged[which] {
                        s.e.device_removed(s.t, device);
                        s.drain();
                        physical.retain(|p| p.0 != device);
                    } else {
                        s.e.device_added(device, info(DeviceKind::Mouse, 1 + which as u32 * 2));
                    }
                    plugged[which] = !plugged[which];
                }
                _ => {}
            }
            s.wait(random(70));
        }
        for (d, b) in physical {
            s.device = Some(d);
            s.release(b);
            s.wait(random(20));
        }
        s.wait(1000);
        // A locked drag and a slow pointer may outlive the buttons, but not mou.
        s.e.release_all(s.t, Release::Stop);
        s.drain();
        assert!(s.down.values().all(|n| *n == 0), "round {round}: {:?}\n{:?}", s.down, s.log);
        assert!(s.e.presses.is_empty() && s.e.candidates.is_empty(), "round {round}");
        assert!(s.e.next_deadline().is_none(), "round {round}");
    }
}

// ---- double presses, locked drags, spaces, app switcher ----

#[test]
fn a_restart_waits_for_every_press_and_its_action() {
    let mut s = Sim::mapped(
        &(map("control-0x00c3", "press = \"button back\"")
            + &map("middle", "click = \"drag-lock\"")
            + &map("back", "double = \"mute\"")),
    );
    assert!(s.e.buttons_idle());
    s.press("left");
    s.moves(20.0, 4.0, Some("left"));
    assert!(!s.e.buttons_idle());
    s.press("button32");
    s.release("left");
    assert!(!s.e.buttons_idle());
    s.press("control-0x00c3");
    s.release("button32");
    assert!(!s.e.buttons_idle());
    s.release("control-0x00c3");
    assert!(s.e.buttons_idle());
    s.click("middle");
    assert!(!s.e.buttons_idle(), "the drag continues after the physical release");
    s.press("left");
    assert!(!s.e.buttons_idle(), "the click ending the drag is still held");
    s.release("left");
    assert!(s.e.buttons_idle());
    s.click("back");
    assert!(!s.e.buttons_idle(), "the first click has not been delivered yet");
    s.wait(500);
    assert!(s.e.buttons_idle());
}

#[test]
fn a_double_press_is_its_own_gesture() {
    let mut s = Sim::mapped(&map("middle", "double = \"mute\""));
    s.click("middle");
    assert_eq!(s.take(), "", "the first press waits");
    s.click("middle");
    assert_eq!(s.take(), "mute");
    s.wait(1000);
    assert_eq!(s.take(), "");
    // Alone, the press keeps its meaning.
    s.click("middle");
    s.wait(300);
    assert_eq!(s.take(), "+middle -middle");
    // Another button does not wait for it, and the order stays.
    s.click("middle");
    s.click("left");
    assert_eq!(s.take(), "+middle -middle +left -left");
    let mut s = Sim::mapped(&map("back", "click = \"copy\"\ndouble = \"paste\"\nlong = \"cut\""));
    s.click("back");
    s.wait(300);
    s.click("back");
    s.click("back");
    s.press("back");
    s.wait(600);
    s.release("back");
    assert_eq!(s.take(), "+cmd+c -cmd+c +cmd+v -cmd+v +cmd+x -cmd+x");
}

#[test]
fn a_locked_drag_lasts_until_the_next_click() {
    let mut s = Sim::mapped(&map("middle", "click = \"drag-lock\""));
    s.click("middle");
    assert_eq!(s.take(), "+left");
    assert!(s.e.needs_motion());
    assert_eq!(s.moves(9.0, 9.0, None), Verdict::Drag(Button::LEFT));
    assert_eq!(s.press("left"), Verdict::Drop);
    assert_eq!(s.release("left"), Verdict::Drop);
    assert_eq!(s.take(), "-left");
    assert_eq!(s.moves(9.0, 9.0, None), Verdict::Pass);
    // The same button ends it as well, and does not start another one.
    s.click("middle");
    s.click("middle");
    assert_eq!(s.take(), "+left -left");
    // Nothing may leave the button down.
    for how in 0..2 {
        s.click("middle");
        match how {
            0 => s.e.device_removed(s.t, MOUSE),
            _ => s.e.release_all(s.t, Release::Stop),
        }
        s.drain();
        assert_eq!(s.take(), "+left -left");
        s.e.device_added(MOUSE, info(DeviceKind::Mouse, 1));
    }
}

#[test]
fn a_drag_moves_through_spaces_and_always_ends() {
    let mut s = Sim::mapped(&map("middle", "drag = \"spaces\""));
    s.click("middle");
    assert_eq!(s.take(), "+middle -middle", "a click stays a click");
    s.press("middle");
    assert_eq!(s.moves(4.0, 1.0, Some("middle")), Verdict::Move);
    for _ in 0..10 {
        assert_eq!(s.moves(45.0, 9.0, Some("middle")), Verdict::Drop);
    }
    s.release("middle");
    let log = s.take();
    assert!(log.contains("dock Began 0.00"), "{log}");
    assert!(log.ends_with("dock Ended 0.50 moving"), "{log}");
    // Resting before letting go means no momentum.
    s.press("middle");
    s.moves(-90.0, 0.0, Some("middle"));
    s.wait(200);
    s.release("middle");
    assert!(s.take().ends_with("dock Ended -0.10"));
    // Up opens Mission Control, once. The way back closes it, and farther down is the other overview.
    s.press("middle");
    for _ in 0..10 {
        s.moves(1.0, -20.0, Some("middle"));
    }
    s.log.retain(|l| !l.starts_with("warp"));
    assert_eq!(s.take(), "mission-control");
    for _ in 0..6 {
        s.moves(0.0, 20.0, Some("middle"));
    }
    s.release("middle");
    s.log.retain(|l| !l.starts_with("warp"));
    assert_eq!(s.take(), "mission-control app-expose");
    assert_eq!(s.moves(9.0, 0.0, None), Verdict::Pass);
    for how in 0..2 {
        s.press("middle");
        s.moves(90.0, 0.0, Some("middle"));
        match how {
            0 => s.e.device_removed(s.t, MOUSE),
            _ => s.e.release_all(s.t, Release::Stop),
        }
        s.drain();
        assert!(s.take().ends_with("dock Cancelled 0.10"));
        s.e.device_added(MOUSE, info(DeviceKind::Mouse, 1));
    }
}

#[test]
fn the_app_switcher_stays_open_while_the_button_is_held() {
    let maps = map("hold back > wheel-down", "action = \"next-app\"")
        + &map("hold back > wheel-up", "action = \"previous-app\"");
    let mut s = Sim::mapped(&maps);
    s.press("back");
    s.wheel(-1.0);
    // macOS now says that Command is down, because mou holds it.
    s.mods = Mods::CMD;
    s.wheel(-1.0);
    s.wait(2000);
    s.wheel(1.0);
    assert_eq!(s.take(), "apps Next apps Next apps Previous");
    s.release("back");
    assert_eq!(s.take(), "apps Done");
    s.mods = Mods::NONE;
    // Held open by a key.
    let mut s = Sim::mapped(&map("option+wheel-down", "action = \"next-app\""));
    s.mods = Mods::OPTION;
    s.wheel(-1.0);
    s.wait(3000);
    assert_eq!(s.take(), "apps Next");
    assert!(!s.e.buttons_idle());
    s.mods = Mods::NONE;
    s.send(Kind::Mods);
    assert_eq!(s.take(), "apps Done");
    assert!(s.e.buttons_idle());
    // Nothing holds it: it closes after a moment.
    let mut s = Sim::mapped(&map("wheel-left", "action = \"next-app\""));
    s.send(Kind::Wheel(notch(0.0, 1.0)));
    s.wait(800);
    assert_eq!(s.take(), "apps Next apps Done");
    // A button switches at once.
    let mut s = Sim::mapped(&map("back", "click = \"next-app\""));
    s.click("back");
    assert_eq!(s.take(), "apps Next apps Done");
}

#[test]
fn the_pointer_is_slow_while_the_button_is_held() {
    let mut s = Sim::mapped(&map("forward", "press = \"slow-pointer\""));
    s.press("forward");
    assert_eq!(s.moves(3.0, 0.0, Some("forward")), Verdict::Move);
    s.release("forward");
    assert_eq!(s.take(), "slow true slow false");
    s.press("forward");
    s.e.device_removed(s.t, MOUSE);
    s.drain();
    assert_eq!(s.take(), "slow true slow false");
    let mut s = Sim::mapped(&map("forward", "click = \"slow-pointer\""));
    s.click("forward");
    s.click("forward");
    assert_eq!(s.take(), "slow true slow false");
}

#[test]
fn a_button_and_the_wheel_pinch_and_rotate() {
    let maps = map("hold right > wheel-up", "action = \"pinch-in\"")
        + &map("hold right > wheel-down", "action = \"rotate-right\"");
    let mut s = Sim::mapped(&maps);
    s.press("right");
    s.wheel(1.0);
    s.wheel(1.0);
    s.wheel(-1.0);
    s.wait(300);
    s.release("right");
    assert_eq!(
        s.take(),
        "pinch Began 0.00 pinch Changed 0.12 pinch Ended 0.00 rotate Began 0.00 rotate Changed -4.00 rotate Ended 0.00"
    );
    let mut s = Sim::new("[[rule]]\nscroll.modifiers.option = \"rotate\"");
    s.mods = Mods::OPTION;
    s.wheel(1.0);
    s.wait(300);
    assert_eq!(s.take(), "rotate Began 0.00 rotate Changed 4.00 rotate Ended 0.00");
}

#[test]
fn going_back_speaks_the_language_of_the_app() {
    let mut s = Sim::mapped(&map("middle", "click = \"go-back\""));
    s.click("middle");
    assert_eq!(s.take(), "+back -back");
    assert!(s.e.needs_app());
    let app = crate::types::AppInfo { bundle_id: "com.apple.Safari".into(), ..Default::default() };
    s.e.set_context(Context { app: Some(Arc::new(app)), ..Default::default() });
    s.click("middle");
    assert_eq!(s.take(), "<swipe");
}

#[test]
fn the_inspector_explains_events() {
    let mut s = Sim::mapped(&map("back", "press = \"run say secret\""));
    s.e.set_tracing(true);
    s.click("back");
    s.wheel(1.0);
    let t = s.e.take_traces();
    assert_eq!((t[0].input.as_str(), t[0].output.as_str()), ("back down", "action: Shell command"));
    assert_eq!(t[0].rules, [0]);
    assert_eq!(t[2].output, "unchanged");
}

#[test]
fn deciding_is_fast() {
    let mut s = Sim::mapped(
        &(map("back", "click = \"mute\"") + "\n[rule.scroll.vertical]\nsmooth = \"ease-in-out\""),
    );
    let start = std::time::Instant::now();
    for _ in 0..10_000 {
        s.wheel(1.0);
    }
    let each = start.elapsed() / 10_000;
    assert!(each < std::time::Duration::from_micros(200), "{each:?} per event in a debug build");
}

#[test]
fn a_pinch_moves_with_the_frames_and_counts_in_full() {
    let mut s = Sim::new("[[rule]]\nscroll.modifiers.ctrl = \"pinch\"");
    s.mods = Mods::CTRL;
    s.wheel(1.0);
    let mut parts = vec![];
    for _ in 0..40 {
        s.t += 8_333_333;
        s.e.on_timer(s.t);
        if s.e.needs_frames() {
            s.e.on_frame(s.t);
        }
        let mut fx = vec![];
        s.e.take_effects(&mut fx);
        parts.extend(fx.iter().filter_map(|f| match f {
            Effect::Touch { phase: Phase::Changed, amount, .. } => Some(*amount),
            _ => None,
        }));
    }
    assert!(parts.len() > 5, "{parts:?}");
    assert!(parts.iter().all(|p| *p > 0.0 && *p < 0.03), "{parts:?}");
    assert!((parts.iter().sum::<f64>() - 0.06).abs() < 1e-9);
    assert!(!s.e.needs_frames());
}

#[test]
fn the_switcher_closes_when_a_debounced_hold_ends() {
    let mut s = Sim::mapped(&format!(
        "buttons.debounce-mode = \"steady\"\nbuttons.debounce-ms = 40\n{}",
        map("hold back > wheel-down", "action = \"next-app\"")
    ));
    s.e.device_added(OTHER, info(DeviceKind::Mouse, 3));
    s.press("back");
    s.wheel(-1.0);
    s.release("back");
    s.wait(10);
    s.press("back");
    s.wait(60);
    assert_eq!(s.take(), "apps Next", "a bounce must not close the switcher");
    s.device = None;
    s.release("back");
    s.wait(41);
    assert_eq!(s.take(), "apps Done");
    assert!(!s.switching);
}

#[test]
fn a_double_press_requires_the_hold_on_both_presses() {
    let mut s = Sim::mapped(&map("hold back > middle", "click = \"mute\"\ndouble = \"play-pause\""));
    s.press("back");
    s.click("middle");
    s.click("middle");
    s.release("back");
    assert_eq!(s.take(), "play-pause");

    s.press("back");
    s.click("middle");
    s.release("back");
    s.click("middle");
    assert_eq!(s.take(), "mute +middle -middle");
}

fn two_receivers(more: &str) -> Sim {
    let mut s = Sim::new(&format!("[[rule]]\nwhen.device = {{ kind = \"mouse\" }}\n{more}"));
    s.e.device_added(OTHER, DeviceInfo { buttons: Some(3), ..info(DeviceKind::Mouse, 3) });
    s.device = None;
    s
}

#[test]
fn a_late_mouse_sender_releases_keys_from_an_inferred_press() {
    let mut s = two_receivers(&map("middle", "press = \"key shift\""));
    s.e.mouse_activity(MOUSE);
    assert_eq!(s.press("middle"), Verdict::Drop);
    s.device = Some(PAD);
    assert_eq!(s.send(Kind::Up { button: Button::MIDDLE }), Verdict::Pass);
    s.device = Some(OTHER);
    assert_eq!(s.release("middle"), Verdict::Drop);
    assert_eq!(s.take(), "+shift -shift");
}

#[test]
fn side_buttons_identify_the_only_capable_receiver_on_first_press() {
    for (app, expected) in [
        ("com.apple.Safari", "<swipe swipe>"),
        ("com.apple.finder", "<swipe swipe>"),
        ("com.google.Chrome", "+back -back +forward -forward"),
    ] {
        let mut s = two_receivers(
            "buttons.back-forward = \"both\"\n[[rule]]\nwhen.device = {product=3}\nbuttons.back-forward = \"off\"",
        );
        s.e.set_context(Context {
            app: Some(Arc::new(crate::types::AppInfo { bundle_id: app.into(), ..Default::default() })),
            ..Default::default()
        });
        s.e.set_tracing(true);
        s.click("back");
        s.device = Some(OTHER);
        s.moves(5.0, 1.0, None);
        s.device = None;
        s.click("forward");
        assert_eq!(s.take(), expected, "{app}");
        for t in s.e.take_traces() {
            assert_eq!((t.device, t.rules), (Some(MOUSE), vec![0]));
        }
    }
}

#[test]
fn a_senderless_drag_scrolls_and_does_not_turn_into_a_click() {
    let mut s = two_receivers("pointer.move-to-scroll = \"middle\"");
    s.device = Some(MOUSE);
    s.press("middle");
    s.device = Some(OTHER);
    s.moves(3.0, 0.0, None);
    s.device = None;
    assert_eq!(s.moves(0.0, 12.0, Some("middle")), Verdict::Drop);
    s.release("middle");
    assert_eq!(s.take(), "scroll -12 0 warp 100 100");
}

#[test]
fn a_senderless_drag_always_ends_its_space_swipe() {
    let mut s = two_receivers(&map("middle", "drag = \"spaces\""));
    s.device = Some(MOUSE);
    s.press("middle");
    s.device = None;
    s.moves(90.0, 0.0, Some("middle"));
    s.release("middle");
    assert!(s.take().ends_with("dock Ended 0.10 moving"));
    assert!(s.e.dock.is_none());
}

#[test]
fn a_drag_without_a_sender_moves_only_its_own_gesture() {
    let mut s = two_receivers(
        &(map("middle", "swipe-right = \"mute\"") + &map("back", "swipe-right = \"play-pause\"")),
    );
    s.device = Some(OTHER);
    s.press("middle");
    s.device = Some(MOUSE);
    s.press("back");
    s.device = None;
    s.moves(75.0, 0.0, Some("middle"));
    assert_eq!(s.take(), "mute");
    s.release("middle");
    s.release("back");
    assert_eq!(s.take(), "+back -back");
}

#[test]
fn a_trackpad_drag_cannot_take_the_swapped_mouse_button() {
    let mut s = two_receivers("buttons.swap-left-right = true");
    s.device = Some(MOUSE);
    s.press("left");
    s.device = Some(PAD);
    assert_eq!(s.moves(4.0, 0.0, Some("left")), Verdict::Pass);
    assert_eq!(s.send(Kind::Up { button: Button::LEFT }), Verdict::Pass);
    s.device = None;
    assert_eq!(s.moves(4.0, 0.0, Some("left")), Verdict::Drag(Button::RIGHT));
    s.release("left");
    assert_eq!(s.take(), "+right -right");
    for device in [None, Some(PAD)] {
        s.device = device;
        for b in ["left", "right"] {
            assert_eq!(s.press(b), Verdict::Pass);
            assert_eq!(s.moves(4.0, 0.0, Some(b)), Verdict::Pass);
            assert_eq!(s.release(b), Verdict::Pass);
        }
    }
}

#[test]
fn a_mouse_move_can_identify_a_later_middle_button_without_watching_every_drag() {
    let mut s = mouse_with_all_buttons(&map("middle", "press = \"mute\""));
    s.device = None;
    assert!(s.e.needs_motion());
    s.device = Some(MOUSE);
    s.moves(1.0, 0.0, None);
    s.device = Some(PAD);
    s.moves(2.0, 0.0, None);
    s.device = None;
    s.click("middle");
    assert_eq!(s.take(), "mute");
}

#[test]
fn mice_with_the_same_rules_need_no_telling_apart() {
    let mute = map("middle", "press = \"mute\"");
    let mut s = two_receivers(&mute);
    assert!(!s.e.needs_motion());
    s.click("middle");
    assert_eq!(s.take(), "mute");
    // A turned wheel has a sender. Without one, it may be somebody else's.
    assert_eq!(s.wheel(1.0), Verdict::Pass);
    for more in [
        "[[rule]]\nwhen.device = { product = 3 }\nbuttons.back-forward = \"off\"",
        "[[rule]]\nwhen.device = { product = 3 }\npointer.move-to-scroll = \"back\"",
    ] {
        assert!(two_receivers(&format!("{mute}\n{more}")).e.needs_motion(), "{more}");
    }
    let other = "[[rule]]\nwhen.device = { product = 3 }\nscroll.vertical.reverse = true";
    assert!(!two_receivers(&format!("{mute}\n{other}")).e.needs_motion());
    // Only the pointer of the mouse that asks for it gets slow.
    assert!(two_receivers(&map("middle", "press = \"slow-pointer\"")).e.needs_motion());
}

#[test]
fn a_senderless_side_button_can_be_held_for_the_wheel_from_startup() {
    let mut s = two_receivers(&map("hold back > wheel-down", "action = \"next-app\""));
    s.press("back");
    s.device = Some(MOUSE);
    s.wheel(-1.0);
    s.device = None;
    s.release("back");
    assert_eq!(s.take(), "apps Next apps Done");
}

fn mouse_with_all_buttons(settings: &str) -> Sim {
    let mut s = two_receivers(&format!("[[rule]]\nwhen.device = {{ product = 1 }}\n{settings}"));
    s.e.device_added(MOUSE, DeviceInfo { buttons: Some(32), ..info(DeviceKind::Mouse, 1) });
    s
}

#[test]
fn every_standard_button_can_click_double_hold_swipe_and_turn_the_wheel() {
    for button in (0..32).map(Button) {
        let b = button.to_string();
        let trigger = if button == Button::LEFT { "cmd+left" } else { &b };
        let gestures = map(
            trigger,
            "click = \"mute\"\ndouble = \"play-pause\"\nlong = \"volume-down\"\nswipe-up = \"space-left\"",
        );
        let mut s = mouse_with_all_buttons(
            &(gestures + &map(&format!("hold {b} > wheel-up"), "action = \"volume-up\"")),
        );
        for sender in [None, Some(MOUSE)] {
            // An unnamed primary press needs a matching HID transition before reaching the engine.
            if sender.is_none() && button < Button::MIDDLE {
                continue;
            }
            if button == Button::MIDDLE {
                s.e.mouse_activity(MOUSE);
            }
            s.device = sender;
            s.mods = if button == Button::LEFT { Mods::CMD } else { Mods::NONE };
            s.click(&b);
            s.wait(300);
            s.click(&b);
            s.click(&b);
            s.press(&b);
            s.wait(600);
            s.release(&b);
            s.press(&b);
            s.device = None;
            s.moves(0.0, -70.0, Some(&b));
            s.release(&b);
            s.wait(300);
            assert_eq!(s.take(), "mute play-pause volume-down space-left", "{b} {sender:?}");

            s.mods = Mods::NONE;
            s.device = sender;
            s.press(&b);
            s.device = Some(OTHER);
            assert_eq!(s.wheel(1.0), Verdict::Pass, "{b}");
            s.device = Some(MOUSE);
            assert_eq!(s.wheel(1.0), Verdict::Drop, "{b}");
            s.device = None;
            s.release(&b);
            let expected = if button == Button::LEFT { "+left volume-up -left" } else { "volume-up" };
            assert_eq!(s.take(), expected, "{b} {sender:?}");
            assert!(s.e.presses.is_empty());
        }
    }
}

#[test]
fn swaps_and_remaps_follow_the_press_even_after_another_mouse_moves() {
    for button in (0..32).map(Button) {
        let b = button.to_string();
        let mut s = if button < Button::MIDDLE {
            mouse_with_all_buttons("buttons.swap-left-right = true")
        } else {
            mouse_with_all_buttons(&map(&b, "press = \"button left\""))
        };
        let target = if button == Button::LEFT { Button::RIGHT } else { Button::LEFT };
        for sender in [Some(MOUSE), None] {
            s.e.mouse_activity(MOUSE);
            s.device = sender;
            let mapped = sender.is_some() || button >= Button::MIDDLE;
            let change = if mapped { Verdict::Button(target) } else { Verdict::Pass };
            let drag = if mapped { Verdict::Drag(target) } else { Verdict::Pass };
            assert_eq!(s.press(&b), change, "{b} {sender:?}");
            s.device = Some(OTHER);
            s.moves(1.0, 0.0, None);
            s.device = None;
            assert_eq!(s.moves(2.0, 0.0, Some(&b)), drag, "{b} {sender:?}");
            assert_eq!(s.release(&b), change, "{b} {sender:?}");
            assert!(s.e.presses.is_empty() && s.down.values().all(|n| *n == 0));
        }
    }
}

#[test]
fn trackpad_clicks_neither_join_nor_cancel_a_mouse_chord() {
    for (a, b, sender) in [("left", "right", Some(MOUSE)), ("button6", "button32", None)] {
        let mut s = mouse_with_all_buttons(&map(&format!("{a}+{b}"), "press = \"key a\""));
        s.device = sender;
        s.press(a);
        s.device = Some(PAD);
        s.click("right");
        s.device = sender;
        s.press(b);
        s.device = None;
        s.release(a);
        s.release(b);
        assert_eq!(s.take(), "+right -right +a -a", "{a}+{b}");
        assert!(s.e.presses.is_empty());
    }
}

// ---- the trackpad next to a mouse ----

/// Two fingers that move on the trackpad, or what macOS adds after they have left it.
fn two_fingers(v: f64, fingers: bool) -> Kind {
    Kind::Wheel(WheelInput { continuous: true, gesture: true, fingers, ..notch(v, 0.0) })
}

#[test]
fn fingers_on_the_trackpad_end_what_the_mouse_wheel_started() {
    let mice = |more: &str| Sim::new(&format!("[[rule]]\nwhen.device = {{ kind = \"mouse\" }}\n{more}"));
    for elastic in [true, false] {
        for sender in [Some(PAD), None] {
            let mut s = mice(&format!("scroll = {{ vertical.smooth = \"smooth\", elastic = {elastic} }}"));
            s.wheel(3.0);
            s.frames(5);
            assert!(s.e.needs_frames());
            s.take();
            s.device = sender;
            assert_eq!(s.send(two_fingers(1.0, true)), Verdict::Pass);
            // At most the end of the glide, and nothing that scrolls.
            assert_eq!(s.take(), if elastic { "scroll 0 0" } else { "" });
            assert!(!s.e.needs_frames());
            s.frames(50);
            assert_eq!(s.take(), "");
        }
    }
    // What is left of an earlier swipe must not take the page from the wheel.
    let mut s = mice("scroll.vertical.smooth = \"smooth\"");
    s.wheel(3.0);
    s.device = Some(PAD);
    assert_eq!(s.send(two_fingers(1.0, false)), Verdict::Pass);
    assert!(s.e.needs_frames());

    let mut s = mice("scroll.modifiers.ctrl = \"pinch\"");
    s.mods = Mods::CTRL;
    s.wheel(1.0);
    s.mods = Mods::NONE;
    s.device = Some(PAD);
    assert_eq!(s.send(two_fingers(1.0, true)), Verdict::Pass);
    assert!(s.take().ends_with("pinch Ended 0.00"));

    let mut s = mice("buttons.auto-scroll = { enabled = true, mode = \"toggle\", spare-links = false }");
    s.click("middle");
    assert!(s.e.needs_frames());
    s.take();
    s.device = Some(PAD);
    assert_eq!(s.send(two_fingers(1.0, true)), Verdict::Pass);
    assert_eq!(s.take(), "mark false");
}

#[test]
fn a_trackpad_click_stops_the_glide_of_the_mouse() {
    let mut s = Sim::new(
        "[[rule]]\nwhen.device = { kind = \"mouse\" }\nscroll = { vertical.smooth = \"smooth\", elastic = false }",
    );
    s.wheel(3.0);
    s.frames(5);
    s.take();
    s.device = Some(PAD);
    assert_eq!(s.press("left"), Verdict::Pass);
    assert!(!s.e.needs_frames());
    s.release("left");
    assert_eq!(s.take(), "+left -left");
}

#[test]
fn a_trackpad_press_whose_release_was_missed_adds_nothing() {
    let mut s = Sim::new("[[rule]]\nwhen.device = { kind = \"mouse\" }\nbuttons.swap-left-right = true");
    s.device = Some(PAD);
    s.press("left");
    // The app got the release, but mou did not see it.
    s.hold("left", -1);
    s.take();
    s.press("left");
    s.release("left");
    assert_eq!(s.take(), "+left -left");
}

#[test]
fn mou_is_only_needed_while_a_rule_can_apply() {
    let mut s = Sim::new("[[rule]]\nwhen.device = { kind = \"mouse\" }\nscroll.vertical.reverse = true");
    assert!(s.e.is_needed());
    s.e.device_removed(s.t, MOUSE);
    assert!(!s.e.is_needed());
    let needed = |s: &mut Sim, rule: &str| {
        s.e.set_config(Arc::new(parse(rule).unwrap()));
        s.e.is_needed()
    };
    assert!(needed(&mut s, "[[rule]]\nwhen.app = \"com.apple.Safari\"\nscroll.vertical.reverse = true"));
    assert!(!needed(&mut s, "[[rule]]\nenabled = false\nscroll.vertical.reverse = true"));
    assert!(needed(&mut s, "[[rule]]\nwhen.device = { kind = \"trackpad\" }\nscroll.vertical.speed = 2.0"));
    assert!(needed(&mut s, "[[rule]]\nwhen.device = { product = 2 }\nscroll.vertical.speed = 2.0"));
    assert!(!needed(&mut s, "[[rule]]\nwhen.device = { product = 9 }\nscroll.vertical.speed = 2.0"));
    s.e.device_added(OTHER, info(DeviceKind::Mouse, 3));
    assert!(s.e.is_needed());
}

/// Every setting there is, for mice only, and random input from both. The trackpad must not notice any of it.
#[test]
fn no_mouse_setting_ever_changes_a_trackpad_event() {
    let mice = "[[rule]]\nwhen.device = { kind = \"mouse\" }\n";
    let configs: Vec<Arc<Config>> = [
        format!(
            "{mice}scroll = {{ vertical = {{ reverse = true, smooth = \"smooth\" }}, horizontal = {{ reverse = true, smooth = \"smooth\" }} }}\n\
             buttons = {{ swap-left-right = true, debounce-ms = 30, back-forward = \"both\" }}"
        ),
        format!(
            "{mice}scroll = {{ vertical = {{ distance = \"3 lines\", speed = 3.0, acceleration = 2.0 }}, modifiers = {{ shift = \"switch-axis\", cmd = \"zoom\", ctrl = \"pinch\", option = \"speed 4\" }} }}\n\
             buttons = {{ debounce-ms = 40, debounce-mode = \"steady\" }}"
        ),
        format!("{mice}pointer.move-to-scroll = \"always\""),
        format!(
            "{mice}pointer.move-to-scroll = \"forward\"\nbuttons.swipe-locks-pointer = true\n{}{}{}{}{}",
            map("back", "click = \"key cmd+w\"\nlong = \"mute\"\nswipe-left = \"mute\""),
            map("left+right", "press = \"key a\"\nrepeat = true"),
            map("cmd+left", "press = \"button right\""),
            map("hold right > wheel-up", "action = \"next-app\""),
            map("middle", "drag = \"spaces\""),
        ),
        format!(
            "{mice}{}{}{}{}",
            map("shift+left", "click = \"mute\"\nlong = \"copy\""),
            map("right", "press = \"slow-pointer\""),
            map("shift+wheel-up", "action = \"volume-up\""),
            map("wheel-down", "action = \"next-app\""),
        ),
    ]
    .iter()
    .map(|c| Arc::new(parse(c).unwrap()))
    .collect();
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) % n
    };
    const NAMES: [&str; 5] = ["left", "right", "middle", "back", "forward"];
    let mut checked = 0;
    for round in 0..2000 {
        let mut s = Sim::new("");
        s.e.set_config(configs[random(5) as usize].clone());
        let mut mouse: Vec<&str> = vec![];
        let mut pad: Vec<&str> = vec![];
        for _ in 0..80 {
            s.mods = Mods([0, 0, 1, 2, 4, 8][random(6) as usize]);
            let (dx, dy) = (random(60) as f64 - 30.0, random(60) as f64 - 30.0);
            if random(2) == 0 {
                s.device = Some(MOUSE);
                let b = NAMES[random(5) as usize];
                match random(5) {
                    0 if !mouse.contains(&b) => {
                        s.press(b);
                        mouse.push(b);
                    }
                    1 if !mouse.is_empty() => {
                        let b = mouse.swap_remove(random(mouse.len() as u64) as usize);
                        s.release(b);
                    }
                    2 => drop(s.moves(dx, dy, mouse.first().copied())),
                    3 => drop(s.wheel(random(9) as f64 - 4.0)),
                    4 => s.e.set_config(configs[random(5) as usize].clone()),
                    _ => {}
                }
            } else {
                // Without a button of the mouse, not even a missing sender may matter.
                s.device = if mouse.is_empty() && random(4) == 0 { None } else { Some(PAD) };
                s.e.on_timer(s.t);
                s.drain();
                s.log.clear();
                let b = NAMES[random(2) as usize];
                let verdict = match random(5) {
                    0 if !pad.contains(&b) => {
                        pad.push(b);
                        s.send(Kind::Down { button: b.parse().unwrap(), clicks: 1 + random(3) as u8 })
                    }
                    1 if !pad.is_empty() => {
                        let b = pad.swap_remove(random(pad.len() as u64) as usize);
                        // A press has to be released by the hand that made it.
                        s.device = Some(PAD);
                        s.send(Kind::Up { button: b.parse().unwrap() })
                    }
                    2 => {
                        s.device = Some(PAD);
                        let ev = Kind::Move { dx, dy, drag: pad.first().map(|b| b.parse().unwrap()) };
                        s.send(ev)
                    }
                    3 => s.send(two_fingers(dy, true)),
                    4 => s.send(two_fingers(dy, false)),
                    _ => continue,
                };
                assert_eq!(verdict, Verdict::Pass, "round {round}: {:?}", s.log);
                // Only the end of something that the mouse had started.
                let quiet = |l: &String| l == "scroll 0 0" || l.starts_with("pinch ");
                assert!(s.log.iter().all(quiet), "round {round}: {:?}", s.log);
                checked += 1;
            }
            s.wait(random(40));
            if random(2) == 0 {
                s.frames(2);
            }
        }
    }
    assert!(checked > 50_000, "{checked}");
}
