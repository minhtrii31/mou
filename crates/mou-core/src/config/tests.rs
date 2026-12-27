use super::*;

const FULL: &str = r#"
# My settings
version = 1

[general]
panic-shortcut = "ctrl+option+cmd+p"
keep-versions = 20

[[profile]]
name = "Gaming"
apps = "com.valvesoftware.*"
shortcut = "ctrl+option+cmd+g"

# Everything with a wheel
[[rule]]
name = "All mice"
when.device = { kind = "mouse" }

[rule.scroll]
elastic = false

[rule.scroll.vertical]
reverse = true          # like the old days
distance = "3 lines"
speed = 1.5
smooth = "custom"
feel = { response = 0.5, speed = 1, acceleration = 0, inertia = 2.5 }

[rule.scroll.modifiers]
shift = "switch-axis"
option = "speed 3"
cmd = "zoom"
ctrl = "pinch"

[rule.pointer]
speed = 0.5
acceleration = "system"
linear = true
move-to-scroll = "cmd+back"

[rule.buttons]
debounce-ms = 40
back-forward = "both"

[rule.buttons.auto-scroll]
enabled = true
trigger = "middle"

[[rule.buttons.map]]
trigger = "back"
click = "space-left"
long = "mission-control"
swipe-up = "show-desktop"

[[rule.buttons.map]]
trigger = "hold back > wheel-up"
action = "volume-up"

[[rule]]
name = "Game"
when = { profile = "Gaming", device = { vendor = 0x046d, product = 0xc08b }, app = ["Steam"], display = "Studio Display" }
hardware.dpi = 1600
"#;

#[test]
fn reads_everything() {
    let c = parse(FULL).unwrap();
    assert_eq!(c.profiles[0].apps, ["com.valvesoftware.*"]);
    let r = &c.rules[0];
    assert_eq!(r.scroll.vertical.as_ref().unwrap().distance, Some(Distance::Lines(3.0)));
    assert_eq!(r.scroll.vertical.as_ref().unwrap().feel.unwrap().inertia, 2.5);
    assert_eq!(r.pointer.acceleration, Some(OrSystem::System));
    assert_eq!(r.buttons.map.as_ref().unwrap().0.len(), 2);
    assert_eq!(c.rules[1].when.device.vendor, Some(0x046d));
    assert_eq!(c.rules[1].hardware.dpi, Some(1600));
}

#[test]
fn files_of_the_first_version_still_work() {
    let old =
        "[[rule]]\nscroll.vertical = { smooth = \"precise\", curve = { attack = 131.0, glide = 70.0 } }";
    let c = parse(old).unwrap();
    let v = c.rules[0].scroll.vertical.as_ref().unwrap();
    assert_eq!((v.smooth, v.feel), (Some(Smoothing::Linear), None));
    assert!(!render(&c).contains("curve"));
}

#[test]
fn an_empty_file_is_valid() {
    assert_eq!(parse("").unwrap(), Config::default());
}

#[test]
fn new_and_existing_settings_check_weekly_and_ask_before_installing() {
    for c in [Config::starter(), parse(FULL).unwrap(), parse("").unwrap()] {
        assert!(c.general.check_updates);
        assert_eq!(c.general.update_interval, UpdateInterval::Weekly);
        assert!(!c.general.install_updates);
    }
}

#[test]
fn update_choices_survive_saving_and_do_not_change_the_mouse_settings() {
    for (name, interval, days) in [
        ("daily", UpdateInterval::Daily, 1),
        ("weekly", UpdateInterval::Weekly, 7),
        ("monthly", UpdateInterval::Monthly, 30),
    ] {
        let old = FULL.replace("[general]", &format!("[general]\nupdate-interval = \"{name}\""));
        let mut c = parse(&old).unwrap();
        assert_eq!(c.general.update_interval, interval);
        assert_eq!(interval.seconds(), days * 86_400);
        c.general.check_updates = false;
        c.general.install_updates = true;
        let saved = update_text(&old, &c);
        assert_eq!(parse(&saved).unwrap(), c);
        assert!(saved.contains("check-updates = false"));
        assert!(saved.contains("install-updates = true"));
        assert!(saved.ends_with(&FULL[FULL.find("[[profile]]").unwrap()..]));
    }
}

#[test]
fn the_icon_in_the_menu_bar_is_there_unless_somebody_hides_it() {
    for c in [Config::starter(), parse(FULL).unwrap(), parse("").unwrap()] {
        assert!(c.general.menu_bar_icon);
    }
    let mut c = parse(FULL).unwrap();
    c.general.menu_bar_icon = false;
    let saved = update_text(FULL, &c);
    assert!(saved.contains("menu-bar-icon = false"));
    assert_eq!(parse(&saved).unwrap(), c);
}

/// Every kind of mistake must point to its exact line.
#[test]
fn errors_point_to_the_line() {
    let cases: &[(&str, &str, &str)] = &[
        ("keep-versions = 20", "update-interval = \"sometimes\"", "sometimes"),
        ("reverse = true  ", "reverse = maybe ", ""),
        ("speed = 1.5", "speed = 99", "0.01 to 20"),
        ("speed = 1.5", "sped = 1.5", "unknown field `sped`"),
        ("smooth = \"custom\"", "smooth = \"wobbly\"", "wobbly"),
        ("inertia = 2.5", "inertia = 9", "0 to 8"),
        ("option = \"speed 3\"", "option = \"fly\"", "`fly`"),
        ("acceleration = \"system\"", "acceleration = -1", "0 to 20"),
        ("debounce-ms = 40", "debounce-ms = 9000", "0 to 500"),
        ("trigger = \"back\"", "trigger = \"bck\"", "unknown button `bck`"),
        ("click = \"space-left\"", "click = \"profile Nope\"", "no profile named `Nope`"),
        ("profile = \"Gaming\"", "profile = \"Work\"", "no profile named `Work`"),
        ("version = 1", "version = 7", "version 7"),
        ("shortcut = \"ctrl+option+cmd+g\"", "shortcut = \"g\"", "blocks normal typing"),
        ("shortcut = \"ctrl+option+cmd+g\"", "shortcut = \"cmd+ctrl+option+p\"", "used twice"),
        ("[rule.pointer]", "[rule.pointer", ""),
    ];
    for (from, to, message) in cases {
        assert!(FULL.contains(from), "{from}");
        let text = FULL.replacen(from, to, 1);
        let e = parse(&text).expect_err(to);
        let line = text[..text.find(to).unwrap()].matches('\n').count() + 1;
        assert_eq!(e.line, line, "{to}: {e}");
        assert!(e.source.contains(to.trim()), "{to}: {e:?}");
        assert!(e.message.contains(message), "{to}: {e}");
        assert!(!e.message.contains('\n'));
    }
    // A mapping that contradicts itself is reported at its first line.
    let text = FULL.replacen("swipe-up = \"show-desktop\"", "press = \"mute\"", 1);
    let e = parse(&text).unwrap_err();
    assert_eq!(e.source, "[[rule.buttons.map]]", "{e}");
}

#[test]
fn duplicate_triggers_and_profiles_are_rejected() {
    let e = parse("[[rule]]\n[[rule.buttons.map]]\ntrigger = \"back\"\nclick = \"mute\"\n[[rule.buttons.map]]\ntrigger = \"back\"\npress = \"mute\"\n").unwrap_err();
    assert!(e.message.contains("mapped twice"), "{e}");
    let e = parse("[[profile]]\nname = \"A\"\n[[profile]]\nname = \"A\"\n").unwrap_err();
    assert_eq!((e.line, e.message.contains("two profiles")), (4, true), "{e}");
}

#[test]
fn rendering_and_parsing_agree() {
    let c = parse(FULL).unwrap();
    let text = render(&c);
    assert_eq!(parse(&text).unwrap(), c, "{text}");
    assert!(text.contains("vendor = 0x046d"), "{text}");
    let starter = Config::starter();
    assert_eq!(parse(&render(&starter)).unwrap(), starter);
}

#[test]
fn saving_without_changes_keeps_the_file() {
    let c = parse(FULL).unwrap();
    assert_eq!(update_text(FULL, &c), FULL);
}

#[test]
fn saving_changes_only_what_changed() {
    let mut c = parse(FULL).unwrap();
    c.rules[0].scroll.vertical.as_mut().unwrap().speed = Some(2.0);
    assert_eq!(update_text(FULL, &c), FULL.replace("speed = 1.5", "speed = 2.0"));

    // Deleting the first rule must not move its comments to the second.
    let mut c = parse(FULL).unwrap();
    c.rules.remove(0);
    let text = update_text(FULL, &c);
    assert_eq!(parse(&text).unwrap(), c);
    assert!(text.contains("# My settings") && !text.contains("like the old days"), "{text}");

    // Moving rules keeps each one's own comments.
    let mut c = parse(FULL).unwrap();
    c.rules.swap(0, 1);
    let text = update_text(FULL, &c);
    assert_eq!(parse(&text).unwrap(), c, "{text}");
    assert!(text.contains("# like the old days"));
    assert!(text.find("\"Game\"").unwrap() < text.find("\"All mice\"").unwrap());

    // Adding a mapping.
    let mut c = parse(FULL).unwrap();
    let mut m = Mapping::new("forward".parse().unwrap());
    m.press = Some(Action::Keys("cmd+w".parse().unwrap()));
    c.rules[0].buttons.map.as_mut().unwrap().0.push(m);
    let text = update_text(FULL, &c);
    assert_eq!(parse(&text).unwrap(), c, "{text}");
    assert!(text.contains("# Everything with a wheel"));
}

#[test]
fn later_values_win_field_by_field() {
    let c = parse(FULL).unwrap();
    let mut a = c.rules[0].scroll.clone();
    let later = ScrollLayer {
        vertical: Some(AxisLayer { reverse: Some(false), ..Default::default() }),
        horizontal: Some(AxisLayer { reverse: Some(true), ..Default::default() }),
        ..Default::default()
    };
    a.merge(&later);
    let v = a.vertical.unwrap();
    assert_eq!((v.reverse, v.speed), (Some(false), Some(1.5)));
    assert_eq!(a.horizontal.unwrap().reverse, Some(true));
}

#[test]
fn mappings_merge_by_trigger() {
    let map = |t: &str, a: &str| {
        let mut m = Mapping::new(t.parse().unwrap());
        m.press = Some(a.parse().unwrap());
        m
    };
    let mut a = Mappings(vec![map("back", "mute"), map("forward", "play-pause")]);
    a.merge(&Mappings(vec![map("back", "default"), map("cmd+back", "minimize-window")]));
    let got: Vec<String> =
        a.0.iter().map(|m| format!("{}={}", m.trigger, m.press.as_ref().unwrap())).collect();
    assert_eq!(got, ["back=default", "forward=play-pause", "cmd+back=minimize-window"]);
}

#[test]
fn app_patterns() {
    let app = AppInfo {
        bundle_id: "com.apple.Safari".into(),
        name: "Safari".into(),
        path: "/Applications/Safari.app".into(),
    };
    for (p, want) in [
        ("com.apple.Safari", true),
        ("com.apple.safari", true),
        ("com.apple.*", true),
        ("Safari", true),
        ("/Applications/Safari.app", true),
        ("/Applications", true),
        ("/Applications/Saf", false),
        ("com.apple", false),
        ("com.apple.SafariTechnologyPreview", false),
    ] {
        assert_eq!(app_matches(p, &app), want, "{p}");
    }
    assert!(!app_matches("com.apple.*", &AppInfo::default()));
}

#[test]
fn a_config_tells_what_it_can_start() {
    let c = parse(
        "version = 1\n[[rule]]\nbuttons.map = [\n\
         { trigger = \"back\", click = \"copy\", long = \"run rm -r x\" },\n\
         { trigger = \"middle\", double = \"open /Applications/Safari.app\" },\n]\n\
         [[rule]]\nenabled = false\nbuttons.map = [{ trigger = \"forward\", press = \"run ls\" }]\n",
    )
    .unwrap();
    // Also rules that are off: one click turns them on.
    let want = ["back: run rm -r x", "middle: open /Applications/Safari.app", "forward: run ls"];
    assert_eq!(c.programs(), want);
}
