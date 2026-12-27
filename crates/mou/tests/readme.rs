//! The README must not promise settings that do not exist.

use mou_core::action::{Action, Command};
use mou_core::config::parse;

const README: &str = include_str!("../../../README.md");

#[test]
fn the_example_is_valid() {
    let example = README.split("```toml").nth(1).and_then(|s| s.split("```").next()).unwrap();
    let c = parse(example).unwrap_or_else(|e| panic!("line {}: {}", e.line, e.message));
    assert_eq!((c.rules.len(), c.profiles.len()), (2, 1));
}

#[test]
fn the_actions_exist_and_all_are_listed() {
    let list = README.split("**Actions**").nth(1).and_then(|s| s.split("## Build").next()).unwrap();
    let names: Vec<&str> = list.split('`').skip(1).step_by(2).collect();
    for n in &names {
        assert!(n.parse::<Action>().is_ok(), "{n}");
    }
    for c in Command::ALL {
        let name = Action::Command(*c).to_string();
        assert!(names.contains(&name.as_str()), "{name} is missing");
    }
}
