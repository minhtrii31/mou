use super::*;
use crate::config::{parse, render};

/// Written for this test; covers every kind of setting of this format.
const SAMPLE: &str = r#"{
  "$schema": "https://example.invalid/schema.json", // a comment
  "schemes": [
    {
      "if": { "device": { "vendorID": "0x1234", "productID": 86, "productName": "Desk Mouse", "category": "mouse" } },
      "scrolling": {
        "reverse": { "vertical": true },
        "distance": { "vertical": "auto", "horizontal": "24px" },
        "acceleration": 1,
        "speed": 0,
        "smoothed": { "enabled": true, "preset": "smooth", "bouncing": true, "response": 0.2, "inertia": 0.2, "speed": 0.2, "acceleration": 0.2 },
        "modifiers": { "command": { "type": "zoom" }, "shift": { "type": "alterOrientation" },
                       "option": { "type": "changeSpeed", "scale": 5 }, "control": { "type": "pinchZoomReversed" } }
      },
      "pointer": { "acceleration": 1.1, "speed": "unset", "disableAcceleration": true, "hardwareDPI": 1600,
                   "redirectsToScroll": true, "redirectsToScrollTrigger": { "input": { "button": 4 }, "modifiers": ["command"] } },
      "logitech": { "highResolutionWheel": true },
      "buttons": {
        "universalBackForward": true,
        "switchPrimaryButtonAndSecondaryButtons": false,
        "clickDebouncing": { "timeout": 45, "resetTimerOnMouseUp": true, "buttons": [0, 1] },
        "swipe": { "threshold": 80, "lockPointer": true },
        "autoScroll": { "enabled": true, "mode": ["hold", "toggle"], "reverse": true, "trigger": { "button": 2, "option": true } },
        "mappings": [
          { "trigger": { "input": { "button": 3 } },
            "outcomes": { "shortPress": "missionControl", "longPress": { "run": "open -a Notes" }, "swipe": { "left": "missionControl.spaceLeft" } } },
          { "trigger": { "input": { "button": 0 }, "simultaneous": [1] }, "outcomes": { "press": { "action": "showDesktop", "behavior": "perform" } } },
          { "trigger": { "input": { "wheel": "up" }, "whileHeld": [4], "modifiers": ["shift"] }, "action": "media.volumeUp" },
          { "trigger": { "input": { "button": { "kind": "logitechControl", "controlID": 195, "productID": "0xB034" } } }, "outcomes": { "shortPress": "appExpose" } },
          { "button": 5, "command": true, "repeat": true, "action": { "keyPress": ["command", "delete"] } },
          { "scroll": "left", "action": { "mouse.wheel.scrollUp": 3 } },
        ],
      },
    },
    { "if": [ { "app": "com.example.one" }, { "display": "Big Screen" }, { "parentApp": "com.example.two" } ],
      "scrolling": { "speed": 2, "reverse": true } },
    { "somethingNew": 1, "buttons": { "mappings": [ { "trigger": { "input": { "button": 9 } }, "outcomes": { "shortPress": "teleport" } } ] } }
  ]
}"#;

#[test]
fn imports_everything_with_a_counterpart() {
    let i = import(SAMPLE).unwrap();
    let r = &i.config.rules[0];
    assert_eq!((r.when.device.vendor, r.when.device.product), (Some(0x1234), Some(86)));
    let v = r.scroll.vertical.as_ref().unwrap();
    assert_eq!((v.reverse, v.distance, v.speed), (Some(true), Some(Distance::System), Some(1.0)));
    assert_eq!(v.smooth, Some(Smoothing::Smooth));
    let feel = Feel { response: 0.2, speed: 0.2, acceleration: 0.2, inertia: 0.2 };
    assert_eq!(v.feel, Some(feel));
    assert_eq!(r.scroll.elastic, Some(true));
    let h = r.scroll.horizontal.as_ref().unwrap();
    assert_eq!((h.reverse, h.distance), (None, Some(Distance::Pixels(24.0))));
    let m = r.scroll.modifiers.as_ref().unwrap();
    assert_eq!(m.option, Some(ModifierAction::Speed(5.0)));
    assert_eq!(m.ctrl, Some(ModifierAction::PinchReversed));
    assert_eq!(r.pointer.acceleration, Some(OrSystem::Value(1.1)));
    assert_eq!(r.pointer.speed, Some(OrSystem::System));
    assert_eq!(r.pointer.linear, Some(true));
    assert_eq!(r.pointer.move_to_scroll.as_ref().unwrap().to_string(), "cmd+forward");
    assert_eq!((r.hardware.dpi, r.hardware.high_resolution_wheel), (Some(1600), Some(true)));
    let b = &r.buttons;
    assert_eq!(
        (b.debounce_ms, b.swipe_distance, b.back_forward),
        (Some(45), Some(80), Some(BackForward::Both))
    );
    let a = b.auto_scroll.as_ref().unwrap();
    assert_eq!((a.mode, a.reverse), (Some(AutoScrollMode::Both), Some(true)));
    assert_eq!(a.trigger.as_ref().unwrap().to_string(), "option+middle");
    let maps: Vec<String> = b.map.as_ref().unwrap().0.iter().map(|m| m.trigger.to_string()).collect();
    assert_eq!(
        maps,
        [
            "back",
            "left+right",
            "hold forward > shift+wheel-up",
            "control-0x00c3",
            "cmd+button6",
            "wheel-left"
        ]
    );
    let keys = &b.map.as_ref().unwrap().0[4];
    // What this format calls "delete" is the backspace key.
    assert_eq!((keys.press.as_ref().unwrap().to_string().as_str(), keys.repeat), ("key cmd+backspace", true));
}

#[test]
fn reports_what_it_cannot_convert() {
    let i = import(SAMPLE).unwrap();
    let lost: Vec<&str> = i.notes.iter().filter(|n| n.lost).map(|n| n.path.as_str()).collect();
    for path in [
        "schemes[1].scrolling.speed",
        "schemes[1].if[2].parentApp",
        "schemes[2].somethingNew",
        "schemes[2].buttons.mappings[0].outcomes.shortPress",
    ] {
        assert!(lost.contains(&path), "{path} is missing in {lost:?}");
    }
    assert_eq!(lost.len(), 4, "{lost:?}");
    assert!(!i.notes.iter().any(|n| n.path.contains("smoothed")), "nothing about it changes");
}

#[test]
fn alternatives_become_separate_rules() {
    let i = import(SAMPLE).unwrap();
    // The condition with `parentApp` must not turn into a rule for everything.
    let whens: Vec<&When> = i.config.rules[1..3].iter().map(|r| &r.when).collect();
    assert_eq!((whens[0].app[0].as_str(), whens[1].display[0].as_str()), ("com.example.one", "Big Screen"));
    assert_eq!(i.config.rules.len(), 4);
}

#[test]
fn the_result_is_a_valid_config() {
    let c = import(SAMPLE).unwrap().config;
    assert_eq!(parse(&render(&c)).unwrap(), c);
}

#[test]
fn old_gesture_settings() {
    let i = import(r#"{"schemes":[{"buttons":{"gesture":{"enabled":true,"button":3,"threshold":60,"actions":{"up":"launchpad"}}}}]}"#).unwrap();
    let b = &i.config.rules[0].buttons;
    let m = &b.map.as_ref().unwrap().0[0];
    assert_eq!(m.swipe_up, Some(Action::Command(Command::Launchpad)));
    assert_eq!(m.swipe_down, Some(Action::Command(Command::AppExpose)));
    assert_eq!(b.swipe_distance, Some(60));
}

#[test]
fn broken_files_are_errors() {
    assert!(import("").is_err());
    assert!(import("[]").is_err());
    assert!(import("{\"schemes\": 3}").is_err());
    let e = import("{\n \"schemes\": [\n oops ]}").unwrap_err();
    assert!(e.contains("line 3"), "{e}");
    assert_eq!(import("{}").unwrap().config.rules.len(), 0);
}

#[test]
fn comments_inside_strings_stay() {
    let i = import(r#"{"schemes":[{"buttons":{"mappings":[{"button":3,"action":{"run":"open https://x.invalid/,}"}}]}}]}"#).unwrap();
    let m = &i.config.rules[0].buttons.map.as_ref().unwrap().0[0];
    assert_eq!(m.press.as_ref().unwrap().to_string(), "run open https://x.invalid/,}");
}
