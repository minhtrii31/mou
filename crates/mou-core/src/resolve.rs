//! Which settings apply right now: merges the matching rules and fills in defaults.

use crate::action::{Action, Distance};
use crate::config::{
    AutoScrollMode, AxisLayer, BackForward, ButtonLayer, Config, DebounceMode, HardwareLayer, Mapping, Merge,
    ModifierLayer, MoveScroll, OrSystem, PointerLayer, Rule, ScrollLayer, Smoothing, When, app_matches,
};
use crate::curve::Style;
use crate::trigger::Trigger;
use crate::types::{AppInfo, Button, DeviceInfo, DeviceKind, MS, Ns};
use std::sync::Arc;

/// Everything besides the device that rules can depend on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Context {
    pub profile: Option<Arc<str>>,
    pub app: Option<Arc<AppInfo>>,
    pub display: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    pub reverse: bool,
    pub distance: Distance,
    pub speed: f64,
    pub acceleration: f64,
    /// If set, `distance`, `speed`, and `acceleration` do not count.
    pub smooth: Option<Style>,
}

impl Axis {
    fn new(l: Option<AxisLayer>) -> Self {
        let l = l.unwrap_or_default();
        Self {
            reverse: l.reverse.unwrap_or(false),
            distance: l.distance.unwrap_or(Distance::System),
            speed: l.speed.unwrap_or(1.0),
            acceleration: l.acceleration.unwrap_or(0.0),
            smooth: l
                .smooth
                .filter(|s| *s != Smoothing::Off)
                .map(|kind| Style { kind, feel: l.feel.unwrap_or(kind.feel()) }),
        }
    }

    /// True if events can go through untouched.
    pub fn is_neutral(&self) -> bool {
        !self.reverse
            && self.distance == Distance::System
            && self.speed == 1.0
            && self.acceleration == 0.0
            && self.smooth.is_none()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AutoScroll {
    pub trigger: Trigger,
    pub mode: AutoScrollMode,
    /// Negative when reversed.
    pub speed: f64,
    pub spare_links: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pointer {
    pub speed: Option<f64>,
    pub acceleration: Option<f64>,
    pub linear: Option<bool>,
    pub focus_follows: bool,
    pub focus_delay: Ns,
    pub focus_raise: bool,
    /// What `slow-pointer` leaves of the speed.
    pub slow_factor: f64,
}

/// Complete settings for one device in one context.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub vertical: Axis,
    pub horizontal: Axis,
    pub elastic: bool,
    pub modifiers: ModifierLayer,
    pub pointer: Pointer,
    pub move_scroll: MoveScroll,
    pub move_scroll_speed: f64,
    pub move_scroll_reverse: bool,
    pub swap_left_right: bool,
    pub debounce: Ns,
    pub debounce_mode: DebounceMode,
    /// Empty means all buttons.
    pub debounce_buttons: Vec<Button>,
    pub back_forward: BackForward,
    pub long_press: Ns,
    pub double_press: Ns,
    pub swipe_distance: f64,
    pub swipe_locks_pointer: bool,
    pub auto_scroll: Option<AutoScroll>,
    pub mappings: Vec<Mapping>,
    pub hardware: HardwareLayer,
    /// Indexes of the rules that matched, in order.
    pub rules: Vec<usize>,
}

impl Default for Resolved {
    fn default() -> Self {
        resolve(&Config::default(), None, &Context::default())
    }
}

pub fn rule_matches(r: &Rule, device: Option<&DeviceInfo>, cx: &Context) -> bool {
    r.enabled && when_matches(&r.when, device, cx)
}

fn when_matches(w: &When, device: Option<&DeviceInfo>, cx: &Context) -> bool {
    w.profile.as_deref().is_none_or(|p| cx.profile.as_deref() == Some(p))
        && (w.device.is_empty() || device.is_some_and(|d| w.device.matches(d)))
        && (w.app.is_empty() || cx.app.as_ref().is_some_and(|a| w.app.iter().any(|p| app_matches(p, a))))
        && (w.display.is_empty() || cx.display.as_ref().is_some_and(|d| w.display.iter().any(|n| **n == **d)))
}

pub fn resolve(config: &Config, device: Option<&DeviceInfo>, cx: &Context) -> Resolved {
    let mut scroll = ScrollLayer::default();
    let mut pointer = PointerLayer::default();
    let mut buttons = ButtonLayer::default();
    let mut hardware = HardwareLayer::default();
    let mut rules = Vec::new();
    for (i, r) in config.rules.iter().enumerate().filter(|(_, r)| rule_matches(r, device, cx)) {
        if r.start_over {
            // What is stored in the mouse itself stays: writing it at every change of the app would wear it out.
            (scroll, pointer, buttons) = Default::default();
            rules.clear();
        }
        rules.push(i);
        scroll.merge(&r.scroll);
        pointer.merge(&r.pointer);
        buttons.merge(&r.buttons);
        hardware.merge(&r.hardware);
    }
    let auto = buttons.auto_scroll.unwrap_or_default();
    let mut mappings = buttons.map.unwrap_or_default().0;
    mappings.retain(|m| m.press != Some(Action::Default) && m.action != Some(Action::Default));
    Resolved {
        vertical: Axis::new(scroll.vertical),
        horizontal: Axis::new(scroll.horizontal),
        elastic: scroll.elastic.unwrap_or(true),
        modifiers: scroll.modifiers.unwrap_or_default(),
        pointer: Pointer {
            speed: pointer.speed.and_then(OrSystem::value),
            acceleration: pointer.acceleration.and_then(OrSystem::value),
            linear: pointer.linear,
            focus_follows: pointer.focus_follows_pointer.unwrap_or(false),
            focus_delay: Ns::from(pointer.focus_delay_ms.unwrap_or(150)) * MS,
            focus_raise: pointer.focus_raise.unwrap_or(false),
            slow_factor: pointer.slow_factor.unwrap_or(0.35),
        },
        move_scroll: pointer.move_to_scroll.unwrap_or(MoveScroll::Off),
        move_scroll_speed: pointer.move_to_scroll_speed.unwrap_or(1.0),
        move_scroll_reverse: pointer.move_to_scroll_reverse.unwrap_or(false),
        swap_left_right: buttons.swap_left_right.unwrap_or(false),
        debounce: Ns::from(buttons.debounce_ms.unwrap_or(0)) * MS,
        debounce_mode: buttons.debounce_mode.unwrap_or(DebounceMode::Fast),
        debounce_buttons: buttons.debounce_buttons.unwrap_or_default(),
        back_forward: buttons.back_forward.unwrap_or(BackForward::Off),
        long_press: Ns::from(buttons.long_press_ms.unwrap_or(500)) * MS,
        double_press: Ns::from(buttons.double_press_ms.unwrap_or(250)) * MS,
        swipe_distance: f64::from(buttons.swipe_distance.unwrap_or(50)),
        swipe_locks_pointer: buttons.swipe_locks_pointer.unwrap_or(false),
        auto_scroll: auto.enabled.unwrap_or(false).then(|| AutoScroll {
            trigger: auto.trigger.unwrap_or_else(|| Trigger::button(Button::MIDDLE)),
            mode: auto.mode.unwrap_or(AutoScrollMode::Hold),
            speed: auto.speed.unwrap_or(1.0) * if auto.reverse == Some(true) { -1.0 } else { 1.0 },
            spare_links: auto.spare_links.unwrap_or(true),
        }),
        mappings,
        hardware,
        rules,
    }
}

/// What a rule gets from the rules above it, for editing it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Above {
    /// Indexes of the rules above that always apply together with it, in order.
    pub rules: Vec<usize>,
    /// Their settings, combined. Name and conditions are empty.
    pub settings: Rule,
}

/// Whether `general` holds whenever `special` does, for a device of this kind.
fn covers(general: &When, special: &When, kind: DeviceKind) -> bool {
    fn same<T: PartialEq>(general: &Option<T>, special: &Option<T>) -> bool {
        general.is_none() || general == special
    }
    let app = |s: &String| {
        general.app.iter().any(|g| match g.strip_suffix('*') {
            Some(start) => s.get(..start.len()).is_some_and(|s| s.eq_ignore_ascii_case(start)),
            None => g.eq_ignore_ascii_case(s),
        })
    };
    let (g, s) = (&general.device, &special.device);
    same(&general.profile, &special.profile)
        && g.kind.is_none_or(|k| k == s.kind.unwrap_or(kind))
        && same(&g.vendor, &s.vendor)
        && same(&g.product, &s.product)
        && same(&g.name, &s.name)
        && same(&g.serial, &s.serial)
        && same(&g.port, &s.port)
        && (general.app.is_empty() || (!special.app.is_empty() && special.app.iter().all(app)))
        && (general.display.is_empty()
            || (!special.display.is_empty() && special.display.iter().all(|d| general.display.contains(d))))
}

impl Rule {
    /// Puts the settings of a later rule on top of the ones here.
    pub fn add_settings(&mut self, later: &Self) {
        self.scroll.merge(&later.scroll);
        self.pointer.merge(&later.pointer);
        self.buttons.merge(&later.buttons);
        self.hardware.merge(&later.hardware);
    }
}

/// What the rule at `index` gets from above. A rule above counts only if it applies wherever this one does. `kind` is what
/// the rule is looked at for if it does not say it itself.
pub fn above(config: &Config, index: usize, kind: DeviceKind) -> Above {
    let mut out = Above::default();
    let Some(rule) = config.rules.get(index) else { return out };
    // As in `resolve`: a rule that starts over keeps only what is stored in the mouse.
    let start_over = |out: &mut Above| {
        out.rules.clear();
        out.settings = Rule { hardware: out.settings.hardware.clone(), ..Rule::default() };
    };
    let rules = config.rules[..index].iter().enumerate();
    for (i, r) in rules.filter(|(_, r)| r.enabled && covers(&r.when, &rule.when, kind)) {
        if r.start_over {
            start_over(&mut out);
        }
        out.rules.push(i);
        out.settings.add_settings(r);
    }
    if rule.start_over {
        start_over(&mut out);
    }
    out
}

/// Picks the profile: a manual choice wins, then the app in front, then none.
pub fn active_profile(
    config: &Config,
    manual: Option<&str>,
    front_app: Option<&AppInfo>,
) -> Option<Arc<str>> {
    if let Some(p) = manual.and_then(|m| config.profiles.iter().find(|p| p.name == m)) {
        return Some(p.name.as_str().into());
    }
    let app = front_app?;
    config
        .profiles
        .iter()
        .find(|p| p.apps.iter().any(|a| app_matches(a, app)))
        .map(|p| p.name.as_str().into())
}

/// The manual choice after "next profile": each profile in turn, then automatic.
pub fn next_profile(config: &Config, manual: Option<&str>) -> Option<String> {
    let next = match manual {
        None => 0,
        Some(m) => config.profiles.iter().position(|p| p.name == m)? + 1,
    };
    config.profiles.get(next).map(|p| p.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::parse;

    fn device(kind: DeviceKind, vendor: u32, product: u32, serial: Option<&str>) -> DeviceInfo {
        DeviceInfo {
            kind,
            vendor,
            product,
            name: "Wireless Mouse".into(),
            serial: serial.map(Into::into),
            location: Some(0x100),
            transport: "USB".into(),
            buttons: Some(5),
        }
    }

    const RULES: &str = r#"
[[profile]]
name = "Game"
apps = "com.game.*"
[[profile]]
name = "Work"

[[rule]]
when.device = { kind = "mouse" }
scroll.vertical = { reverse = true, speed = 2.0 }
buttons.map = [{ trigger = "back", press = "mute" }, { trigger = "forward", press = "play-pause" }]

[[rule]]
when.app = "com.apple.Safari"
scroll.vertical = { speed = 3.0 }

[[rule]]
when = { device = { vendor = 1, product = 2 }, display = "Studio" }
scroll.horizontal.reverse = true

[[rule]]
when.profile = "Game"
pointer.linear = true
buttons.map = [{ trigger = "back", press = "default" }]

[[rule]]
enabled = false
scroll.vertical.reverse = false
"#;

    fn app(id: &str) -> Arc<AppInfo> {
        Arc::new(AppInfo { bundle_id: id.into(), ..Default::default() })
    }

    #[test]
    fn later_rules_override_earlier_ones() {
        let c = parse(RULES).unwrap();
        let mouse = device(DeviceKind::Mouse, 1, 2, None);
        let r = resolve(&c, Some(&mouse), &Context::default());
        assert_eq!((r.vertical.reverse, r.vertical.speed, r.rules.as_slice()), (true, 2.0, &[0][..]));
        let cx = Context { app: Some(app("com.apple.Safari")), ..Default::default() };
        let r = resolve(&c, Some(&mouse), &cx);
        assert_eq!((r.vertical.reverse, r.vertical.speed, r.rules.as_slice()), (true, 3.0, &[0, 1][..]));
    }

    #[test]
    fn mouse_rules_leave_the_trackpad_alone() {
        let c = parse(RULES).unwrap();
        let pad = device(DeviceKind::Trackpad, 0x5ac, 0x341, None);
        let r = resolve(&c, Some(&pad), &Context::default());
        assert!(r.vertical.is_neutral() && r.mappings.is_empty() && r.rules.is_empty());
        // An event from an unknown device must not get mouse settings either.
        assert!(resolve(&c, None, &Context::default()).vertical.is_neutral());
    }

    #[test]
    fn display_and_device_conditions_combine() {
        let c = parse(RULES).unwrap();
        let cx = Context { display: Some("Studio".into()), ..Default::default() };
        assert!(resolve(&c, Some(&device(DeviceKind::Mouse, 1, 2, None)), &cx).horizontal.reverse);
        assert!(!resolve(&c, Some(&device(DeviceKind::Mouse, 1, 3, None)), &cx).horizontal.reverse);
        assert!(
            !resolve(&c, Some(&device(DeviceKind::Mouse, 1, 2, None)), &Context::default())
                .horizontal
                .reverse
        );
    }

    #[test]
    fn a_profile_only_adds_its_differences() {
        let c = parse(RULES).unwrap();
        let mouse = device(DeviceKind::Mouse, 1, 2, None);
        let cx = Context { profile: Some("Game".into()), ..Default::default() };
        let r = resolve(&c, Some(&mouse), &cx);
        assert_eq!(r.pointer.linear, Some(true));
        assert!(r.vertical.reverse);
        // `default` removed the mapping of "back" but not the other one.
        assert_eq!(r.mappings.len(), 1);
        assert_eq!(r.mappings[0].trigger.to_string(), "forward");
    }

    #[test]
    fn serial_numbers_tell_identical_mice_apart() {
        let c =
            parse("[[rule]]\nwhen.device = { vendor = 1, serial = \"A\" }\nscroll.vertical.reverse = true")
                .unwrap();
        let cx = Context::default();
        assert!(resolve(&c, Some(&device(DeviceKind::Mouse, 1, 2, Some("A"))), &cx).vertical.reverse);
        assert!(!resolve(&c, Some(&device(DeviceKind::Mouse, 1, 2, Some("B"))), &cx).vertical.reverse);
        assert!(!resolve(&c, Some(&device(DeviceKind::Mouse, 1, 2, None)), &cx).vertical.reverse);
    }

    #[test]
    fn a_rule_knows_what_it_gets_from_above() {
        let c = parse(
            r#"
[[rule]]
when.device = { kind = "mouse" }
scroll.vertical = { reverse = true, speed = 2.0 }
hardware.dpi = 800
[[rule]]
when = { app = "com.apple.*", device = { kind = "mouse" } }
scroll.vertical.speed = 3.0
[[rule]]
when = { app = "com.apple.Safari", device = { kind = "mouse" } }
[[rule]]
when.app = ["com.apple.Safari", "org.other"]
[[rule]]
when.device.kind = "trackpad"
[[rule]]
enabled = false
[[rule]]
start-over = true
when.device.kind = "mouse"
"#,
        )
        .unwrap();
        let get = |i| {
            let a = above(&c, i, DeviceKind::Mouse);
            let v = a.settings.scroll.vertical.unwrap_or_default();
            (a.rules, v.reverse, v.speed, a.settings.hardware.dpi)
        };
        assert_eq!(get(0), (vec![], None, None, None));
        assert_eq!(get(1), (vec![0], Some(true), Some(2.0), Some(800)));
        assert_eq!(get(2), (vec![0, 1], Some(true), Some(3.0), Some(800)));
        assert_eq!(get(3), (vec![0], Some(true), Some(2.0), Some(800)), "one of its apps is another one");
        assert_eq!(get(4), (vec![], None, None, None));
        assert_eq!(get(6), (vec![], None, None, Some(800)));
        assert_eq!(above(&c, 99, DeviceKind::Mouse), Above::default());
        // Rules above that surely apply lead to the same result as resolving.
        let cx = Context { app: Some(app("com.apple.Safari")), ..Default::default() };
        let mut c = c.clone();
        c.rules.truncate(3);
        let real = resolve(&c, Some(&device(DeviceKind::Mouse, 1, 2, None)), &cx);
        assert_eq!((Some(real.vertical.reverse), Some(real.vertical.speed)), (get(2).1, get(2).2));
    }

    #[test]
    fn mou_can_be_off_in_one_app() {
        let mut c = parse(RULES).unwrap();
        let own = c.app_rule("com.example.Remote", "Remote");
        c.rules[own].scroll.vertical = Some(AxisLayer { speed: Some(5.0), ..Default::default() });
        let mouse = device(DeviceKind::Mouse, 1, 2, None);
        let there = Context { app: Some(app("com.example.Remote")), ..Default::default() };
        let speed = |c: &Config, cx: &Context| resolve(c, Some(&mouse), cx).vertical.speed;
        assert_eq!(speed(&c, &there), 5.0);

        c.set_off_in("com.example.Remote", "Remote", true);
        c.set_off_in("com.example.Remote", "Remote", true);
        assert!(c.is_off_in("com.example.Remote") && !c.is_off_in("com.apple.Safari"));
        let r = resolve(&c, Some(&mouse), &there);
        assert!(r.vertical.is_neutral() && r.mappings.is_empty() && r.pointer.speed.is_none());
        assert_eq!(r.rules, [c.rules.len() - 1]);
        assert_eq!(speed(&c, &Context::default()), 2.0);
        // It survives the file, and the settings for the app are still there afterwards.
        let mut c = parse(&crate::config::render(&c)).unwrap();
        assert!(c.is_off_in("com.example.Remote"));
        c.set_off_in("com.example.Remote", "Remote", false);
        assert_eq!((speed(&c, &there), c.app_rule("com.example.Remote", "Remote")), (5.0, own));
    }

    #[test]
    fn the_rule_for_every_mouse() {
        let mut c = parse(RULES).unwrap();
        assert_eq!(c.everyday_rule(), 0);
        c.rules.remove(0);
        let count = c.rules.len();
        assert_eq!((c.find_everyday(), c.everyday_rule(), c.rules.len()), (None, 0, count + 1));
    }

    #[test]
    fn profile_choice() {
        let c = parse(RULES).unwrap();
        let game = AppInfo { bundle_id: "com.game.x".into(), ..Default::default() };
        assert_eq!(active_profile(&c, None, Some(&game)).as_deref(), Some("Game"));
        assert_eq!(active_profile(&c, Some("Work"), Some(&game)).as_deref(), Some("Work"));
        assert_eq!(active_profile(&c, Some("Deleted"), None), None);
        assert_eq!(next_profile(&c, None).as_deref(), Some("Game"));
        assert_eq!(next_profile(&c, Some("Game")).as_deref(), Some("Work"));
        assert_eq!(next_profile(&c, Some("Work")), None);
    }
}
