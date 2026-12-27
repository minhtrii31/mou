//! What starts a mapping: `middle`, `cmd+back`, `left+right`, `hold back > wheel-up`.

use crate::text::t;
use crate::tf;
use crate::types::{Button, Dir, Mods};
use std::fmt;
use std::str::FromStr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// One button, or several pressed together. Sorted, without duplicates, never empty.
    Buttons(Vec<Button>),
    Wheel(Dir),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    pub mods: Mods,
    /// Buttons that must already be down. Sorted.
    pub hold: Vec<Button>,
    pub input: Input,
}

impl Trigger {
    pub fn button(b: Button) -> Self {
        Self { mods: Mods::NONE, hold: vec![], input: Input::Buttons(vec![b]) }
    }

    pub fn buttons(&self) -> &[Button] {
        match &self.input {
            Input::Buttons(b) => b,
            Input::Wheel(_) => &[],
        }
    }

    /// Everything that would make this trigger unusable or dangerous.
    pub fn check(&self) -> Result<(), String> {
        if self.hold.iter().any(|b| self.buttons().contains(b)) {
            return Err(tf!("`{}`: a held button cannot also be the one that is pressed", self));
        }
        if self.input == Input::Buttons(vec![Button::LEFT]) && self.mods.is_empty() && self.hold.is_empty() {
            return Err(t("the left button alone cannot be mapped, because the Mac would be hard to use; add a modifier key or another button").into());
        }
        if self.hold == [Button::LEFT] && self.mods.is_empty() && matches!(self.input, Input::Buttons(_)) {
            return Err(t("holding only the left button would break dragging; add a modifier key").into());
        }
        Ok(())
    }
}

impl fmt::Display for Trigger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.hold.is_empty() {
            f.write_str("hold ")?;
            for (i, b) in self.hold.iter().enumerate() {
                write!(f, "{}{b}", if i > 0 { "+" } else { "" })?;
            }
            f.write_str(" > ")?;
        }
        if !self.mods.is_empty() {
            write!(f, "{}+", self.mods)?;
        }
        match &self.input {
            Input::Buttons(buttons) => {
                for (i, b) in buttons.iter().enumerate() {
                    write!(f, "{}{b}", if i > 0 { "+" } else { "" })?;
                }
                Ok(())
            }
            Input::Wheel(d) => write!(f, "wheel-{}", d.name()),
        }
    }
}

impl FromStr for Trigger {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let text = s.trim().to_lowercase();
        let (hold_text, main) = match text.split_once('>') {
            Some((h, m)) => {
                let h = h
                    .trim()
                    .strip_prefix("hold ")
                    .ok_or_else(|| tf!("`{}`: write the held button like this: `hold back > wheel-up`", s))?;
                (Some(h.to_string()), m.trim().to_string())
            }
            None => (None, text),
        };
        let mut hold = Vec::new();
        for part in hold_text.iter().flat_map(|h| h.split('+')) {
            push_unique(&mut hold, part.trim().parse()?)?;
        }
        hold.sort();

        let mut mods = Mods::NONE;
        let mut buttons = Vec::new();
        let mut wheel = None;
        for part in main.split('+').map(str::trim) {
            if let Some(m) = Mods::parse_one(part) {
                mods = mods.with(m);
            } else if let Some(d) = part.strip_prefix("wheel-") {
                let dir = Dir::parse(d).ok_or_else(|| tf!("unknown wheel direction `{}`", part))?;
                if wheel.replace(dir).is_some() {
                    return Err(tf!("`{}`: use one wheel direction", s));
                }
            } else if part.is_empty() {
                return Err(tf!("`{}`: a button or wheel direction is missing", s));
            } else {
                push_unique(&mut buttons, part.parse()?)?;
            }
        }
        buttons.sort();
        let input = match (wheel, buttons.is_empty()) {
            (Some(d), true) => Input::Wheel(d),
            (Some(_), false) => {
                return Err(tf!("`{}`: for a button plus the wheel, write `hold back > wheel-up`", s));
            }
            (None, false) => Input::Buttons(buttons),
            (None, true) => return Err(tf!("`{}`: a button or wheel direction is missing", s)),
        };
        let t = Self { mods, hold, input };
        t.check()?;
        Ok(t)
    }
}

fn push_unique(list: &mut Vec<Button>, b: Button) -> Result<(), String> {
    if list.contains(&b) {
        return Err(tf!("`{}` appears twice", b));
    }
    list.push(b);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triggers_survive_a_round_trip() {
        for s in [
            "middle",
            "cmd+back",
            "ctrl+option+shift+cmd+forward",
            "left+right",
            "hold back > wheel-up",
            "hold right > cmd+wheel-down",
            "hold back+forward > middle",
            "option+wheel-left",
            "button8",
            "control-0x00c3",
        ] {
            assert_eq!(s.parse::<Trigger>().unwrap().to_string(), s);
        }
    }

    #[test]
    fn order_does_not_matter() {
        assert_eq!("right+left".parse::<Trigger>().unwrap(), "left+right".parse().unwrap());
        assert_eq!("shift+cmd+back".parse::<Trigger>().unwrap(), "cmd+shift+back".parse().unwrap());
    }

    #[test]
    fn dangerous_or_meaningless_triggers_are_rejected() {
        for s in [
            "left",
            "",
            "cmd",
            "back+wheel-up",
            "hold back > back",
            "back > middle",
            "wheel-up+wheel-down",
            "back+back",
            "hold left > middle",
            "hold  > back",
        ] {
            assert!(s.parse::<Trigger>().is_err(), "{s}");
        }
        assert!("cmd+left".parse::<Trigger>().is_ok());
    }
}
