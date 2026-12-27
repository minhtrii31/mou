//! The documentation must not promise settings that do not exist.

use mou_core::action::{Action, Command};
use mou_core::config::parse;

const SETTINGS: &str = include_str!("../../../docs/CONFIGURATION.md");

#[test]
fn the_example_is_valid() {
    let example = SETTINGS.split("```toml").nth(1).and_then(|s| s.split("```").next()).unwrap();
    let c = parse(example).unwrap_or_else(|e| panic!("line {}: {}", e.line, e.message));
    assert_eq!((c.rules.len(), c.profiles.len()), (2, 1));
}

#[test]
fn the_actions_exist_and_all_are_listed() {
    let list = SETTINGS.split("**Actions**").nth(1).unwrap();
    let names: Vec<&str> = list.split('`').skip(1).step_by(2).collect();
    for n in &names {
        assert!(n.parse::<Action>().is_ok(), "{n}");
    }
    for c in Command::ALL {
        let name = Action::Command(*c).to_string();
        assert!(names.contains(&name.as_str()), "{name} is missing");
    }
}

#[test]
fn every_document_names_this_version() {
    let version = env!("CARGO_PKG_VERSION");
    let badge = include_str!("../../../docs/images/badge-release.svg");
    assert_eq!(badge.matches(&format!("v{version}<")).count(), 2, "docs/images/badge-release.svg");
    let changes = include_str!("../../../CHANGELOG.md");
    assert!(changes.contains(&format!("## [{version}] - ")), "a section in CHANGELOG.md");
    assert!(changes.contains(&format!("\n[{version}]: ")), "the link at the end of CHANGELOG.md");
    assert!(include_str!("../../../assets/release.json").contains(&format!("\"{version}\"")), "release.json");
}
