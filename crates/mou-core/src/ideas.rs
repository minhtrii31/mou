//! Ready-made mappings for what people buy other apps for. One click adds them to a rule, where they are
//! normal mappings that can be changed.

use crate::config::{Mapping, Mappings};

pub struct Idea {
    pub group: &'static str,
    pub title: &'static str,
    /// Trigger, setting, and value of each mapping.
    parts: &'static [(&'static str, &'static str, &'static str)],
}

const fn idea(
    group: &'static str,
    title: &'static str,
    parts: &'static [(&'static str, &'static str, &'static str)],
) -> Idea {
    Idea { group, title, parts }
}

const WINDOWS: &str = "Windows and Spaces";
const READING: &str = "Reading and browsing";
const WORK: &str = "Writing and office";
const DESIGN: &str = "Drawing, photos, and maps";
const EASY: &str = "Easy on the hand";

pub static IDEAS: &[Idea] = &[
    idea(
        WINDOWS,
        "Hold the middle button and move: through Spaces, up for Mission Control",
        &[("middle", "drag", "spaces")],
    ),
    idea(
        WINDOWS,
        "Hold Back and turn the wheel: switch between apps",
        &[
            ("hold back > wheel-down", "action", "next-app"),
            ("hold back > wheel-up", "action", "previous-app"),
        ],
    ),
    idea(
        WINDOWS,
        "Left and right button together: Mission Control",
        &[("left+right", "click", "mission-control")],
    ),
    idea(
        READING,
        "Hold Forward and turn the wheel: from tab to tab",
        &[
            ("hold forward > wheel-down", "action", "next-tab"),
            ("hold forward > wheel-up", "action", "previous-tab"),
        ],
    ),
    idea(
        READING,
        "Press Back or Forward long: start or end of the page",
        &[("back", "long", "page-top"), ("forward", "long", "page-end")],
    ),
    idea(
        READING,
        "Hold the right button and turn the wheel: volume",
        &[
            ("hold right > wheel-up", "action", "volume-up"),
            ("hold right > wheel-down", "action", "volume-down"),
        ],
    ),
    idea(
        WORK,
        "Press Back long to copy, Forward long to paste",
        &[("back", "long", "copy"), ("forward", "long", "paste")],
    ),
    idea(
        WORK,
        "Double-press the middle button: screenshot of an area",
        &[("middle", "double", "screenshot-area")],
    ),
    idea(
        DESIGN,
        "Hold the right button and turn the wheel: zoom smoothly",
        &[
            ("hold right > wheel-up", "action", "pinch-in"),
            ("hold right > wheel-down", "action", "pinch-out"),
        ],
    ),
    idea(
        DESIGN,
        "Hold Forward: the pointer slows down for precise work",
        &[("forward", "press", "slow-pointer")],
    ),
    idea(
        DESIGN,
        "Hold Back and turn the wheel: undo and redo",
        &[("hold back > wheel-up", "action", "undo"), ("hold back > wheel-down", "action", "redo")],
    ),
    idea(
        EASY,
        "Press the middle button long: drag without holding, until the next click",
        &[("middle", "long", "drag-lock")],
    ),
    idea(
        EASY,
        "Left and right button together: middle click, for mice without one",
        &[("left+right", "press", "button middle")],
    ),
];

impl Idea {
    /// The mappings it consists of.
    pub fn mappings(&self) -> Vec<Mapping> {
        self.parts
            .iter()
            .filter_map(|(trigger, setting, value)| {
                let mut m = Mapping::new(trigger.parse().ok()?);
                match *setting {
                    "drag" => m.drag = Some(crate::config::DragMode::Spaces),
                    "press" => m.press = Some(value.parse().ok()?),
                    "click" => m.click = Some(value.parse().ok()?),
                    "long" => m.long = Some(value.parse().ok()?),
                    "double" => m.double = Some(value.parse().ok()?),
                    _ => m.action = Some(value.parse().ok()?),
                }
                Some(m)
            })
            .collect()
    }

    pub fn is_used(&self, in_rule: &Mappings) -> bool {
        self.mappings().iter().all(|m| in_rule.0.iter().any(|x| x.trigger == m.trigger && x.contains(m)))
    }

    /// Adds it to a rule. Other gestures of the same buttons stay if they can live together.
    pub fn add_to(&self, rule: &mut Mappings) {
        for m in self.mappings() {
            match rule.0.iter_mut().find(|x| x.trigger == m.trigger) {
                Some(old) => *old = old.with(&m),
                None => rule.0.push(m),
            }
        }
    }

    pub fn remove_from(&self, rule: &mut Mappings) {
        for m in self.mappings() {
            if let Some(i) = rule.0.iter().position(|x| x.trigger == m.trigger) {
                match rule.0[i].without(&m) {
                    Some(rest) => rule.0[i] = rest,
                    None => {
                        rule.0.remove(i);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_idea_is_valid_and_can_be_taken_back() {
        for i in IDEAS {
            let maps = i.mappings();
            assert_eq!(maps.len(), i.parts.len(), "{}", i.title);
            assert!(maps.iter().all(|m| m.check().is_ok()), "{}", i.title);
            let mut rule = Mappings::default();
            assert!(!i.is_used(&rule));
            i.add_to(&mut rule);
            assert!(i.is_used(&rule), "{}", i.title);
            i.remove_from(&mut rule);
            assert_eq!(rule, Mappings::default(), "{}", i.title);
        }
    }

    #[test]
    fn ideas_can_be_combined_in_any_order() {
        for a in IDEAS {
            for b in IDEAS {
                let mut rule = Mappings::default();
                a.add_to(&mut rule);
                b.add_to(&mut rule);
                assert!(b.is_used(&rule), "{} + {}", a.title, b.title);
                assert!(rule.0.iter().all(|m| m.check().is_ok()), "{} + {}", a.title, b.title);
            }
        }
        // Both use the middle button, for different movements of it.
        let mut rule = Mappings::default();
        IDEAS[0].add_to(&mut rule);
        IDEAS.iter().find(|i| i.title.contains("until the next click")).unwrap().add_to(&mut rule);
        assert_eq!(rule.0.len(), 1);
        assert!(IDEAS[0].is_used(&rule));
    }
}
