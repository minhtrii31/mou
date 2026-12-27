//! Keyboard keys by name, and key combinations such as `cmd+shift+4`.

use crate::text::t;
use crate::tf;
use crate::types::Mods;
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

/// How to find the virtual key code of a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    /// The position is the same on every keyboard layout.
    Fixed,
    /// Depends on the layout; look for the key that types this character. The code is the US position.
    Char(char),
    Modifier(Mods),
}

pub struct KeyDef {
    pub name: &'static str,
    pub code: u16,
    pub kind: KeyKind,
}

const fn fixed(name: &'static str, code: u16) -> KeyDef {
    KeyDef { name, code, kind: KeyKind::Fixed }
}
const fn ch(name: &'static str, c: char, code: u16) -> KeyDef {
    KeyDef { name, code, kind: KeyKind::Char(c) }
}
const fn modifier(name: &'static str, m: Mods, code: u16) -> KeyDef {
    KeyDef { name, code, kind: KeyKind::Modifier(m) }
}

#[rustfmt::skip]
pub static KEYS: &[KeyDef] = &[
    modifier("cmd", Mods::CMD, 0x37), modifier("shift", Mods::SHIFT, 0x38),
    modifier("option", Mods::OPTION, 0x3A), modifier("ctrl", Mods::CTRL, 0x3B),
    modifier("right-cmd", Mods::CMD, 0x36), modifier("right-shift", Mods::SHIFT, 0x3C),
    modifier("right-option", Mods::OPTION, 0x3D), modifier("right-ctrl", Mods::CTRL, 0x3E),
    ch("a", 'a', 0x00), ch("b", 'b', 0x0B), ch("c", 'c', 0x08), ch("d", 'd', 0x02), ch("e", 'e', 0x0E),
    ch("f", 'f', 0x03), ch("g", 'g', 0x05), ch("h", 'h', 0x04), ch("i", 'i', 0x22), ch("j", 'j', 0x26),
    ch("k", 'k', 0x28), ch("l", 'l', 0x25), ch("m", 'm', 0x2E), ch("n", 'n', 0x2D), ch("o", 'o', 0x1F),
    ch("p", 'p', 0x23), ch("q", 'q', 0x0C), ch("r", 'r', 0x0F), ch("s", 's', 0x01), ch("t", 't', 0x11),
    ch("u", 'u', 0x20), ch("v", 'v', 0x09), ch("w", 'w', 0x0D), ch("x", 'x', 0x07), ch("y", 'y', 0x10),
    ch("z", 'z', 0x06),
    ch("0", '0', 0x1D), ch("1", '1', 0x12), ch("2", '2', 0x13), ch("3", '3', 0x14), ch("4", '4', 0x15),
    ch("5", '5', 0x17), ch("6", '6', 0x16), ch("7", '7', 0x1A), ch("8", '8', 0x1C), ch("9", '9', 0x19),
    ch("equal", '=', 0x18), ch("minus", '-', 0x1B), ch("semicolon", ';', 0x29), ch("quote", '\'', 0x27),
    ch("comma", ',', 0x2B), ch("period", '.', 0x2F), ch("slash", '/', 0x2C), ch("backslash", '\\', 0x2A),
    ch("grave", '`', 0x32), ch("left-bracket", '[', 0x21), ch("right-bracket", ']', 0x1E),
    fixed("return", 0x24), fixed("tab", 0x30), fixed("space", 0x31), fixed("backspace", 0x33),
    fixed("escape", 0x35), fixed("caps-lock", 0x39), fixed("delete", 0x75),
    fixed("arrow-left", 0x7B), fixed("arrow-right", 0x7C), fixed("arrow-down", 0x7D), fixed("arrow-up", 0x7E),
    fixed("home", 0x73), fixed("end", 0x77), fixed("page-up", 0x74), fixed("page-down", 0x79),
    fixed("f1", 0x7A), fixed("f2", 0x78), fixed("f3", 0x63), fixed("f4", 0x76), fixed("f5", 0x60),
    fixed("f6", 0x61), fixed("f7", 0x62), fixed("f8", 0x64), fixed("f9", 0x65), fixed("f10", 0x6D),
    fixed("f11", 0x67), fixed("f12", 0x6F), fixed("f13", 0x69), fixed("f14", 0x6B), fixed("f15", 0x71),
    fixed("f16", 0x6A), fixed("f17", 0x40), fixed("f18", 0x4F), fixed("f19", 0x50), fixed("f20", 0x5A),
    fixed("numpad0", 0x52), fixed("numpad1", 0x53), fixed("numpad2", 0x54), fixed("numpad3", 0x55),
    fixed("numpad4", 0x56), fixed("numpad5", 0x57), fixed("numpad6", 0x58), fixed("numpad7", 0x59),
    fixed("numpad8", 0x5B), fixed("numpad9", 0x5C), fixed("numpad-plus", 0x45), fixed("numpad-minus", 0x4E),
    fixed("numpad-multiply", 0x43), fixed("numpad-divide", 0x4B), fixed("numpad-enter", 0x4C),
    fixed("numpad-equal", 0x51), fixed("numpad-decimal", 0x41), fixed("numpad-clear", 0x47),
];

/// A key, as an index into [`KEYS`].
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key(u8);

impl Key {
    pub fn def(self) -> &'static KeyDef {
        &KEYS[self.0 as usize]
    }

    pub fn modifier(self) -> Option<Mods> {
        match self.def().kind {
            KeyKind::Modifier(m) => Some(m),
            _ => None,
        }
    }

    /// Finds the key at a virtual key code, assuming a US layout.
    pub fn from_code(code: u16) -> Option<Self> {
        KEYS.iter().position(|k| k.code == code).map(|i| Self(i as u8))
    }

    /// Finds the key that types a character.
    pub fn from_char(c: char) -> Option<Self> {
        KEYS.iter().position(|k| k.kind == KeyKind::Char(c)).map(|i| Self(i as u8))
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.def().name)
    }
}

impl FromStr for Key {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let name = match s {
            "command" => "cmd",
            "opt" | "alt" => "option",
            "control" => "ctrl",
            "enter" => "return",
            "esc" => "escape",
            "=" => "equal",
            "-" => "minus",
            ";" => "semicolon",
            "'" => "quote",
            "," => "comma",
            "." => "period",
            "/" => "slash",
            "\\" => "backslash",
            "`" => "grave",
            "[" => "left-bracket",
            "]" => "right-bracket",
            other => other,
        };
        KEYS.iter()
            .position(|k| k.name == name)
            .map(|i| Self(i as u8))
            .ok_or_else(|| tf!("unknown key `{}`", s))
    }
}

/// Keys pressed together, in the order they go down.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Combo(pub Arc<[Key]>);

impl Combo {
    pub fn new(keys: Vec<Key>) -> Self {
        Self(keys.into())
    }

    pub fn mods(&self) -> Mods {
        self.0.iter().filter_map(|k| k.modifier()).fold(Mods::NONE, Mods::with)
    }

    /// The modifiers and the single other key, as a global shortcut needs them.
    pub fn as_hotkey(&self) -> Result<(Mods, Key), String> {
        let mut rest = self.0.iter().filter(|k| k.modifier().is_none());
        match (rest.next(), rest.next()) {
            (Some(&key), None) => {
                let function = key.def().name.starts_with('f') && key.def().name.len() > 1;
                if self.mods().without(Mods::SHIFT).is_empty() && !function {
                    return Err(tf!(
                        "`{}` needs cmd, option, or ctrl, otherwise it blocks normal typing",
                        self
                    ));
                }
                Ok((self.mods(), key))
            }
            _ => Err(tf!("`{}` must be modifiers plus exactly one other key", self)),
        }
    }
}

impl fmt::Display for Combo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, k) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str("+")?;
            }
            f.write_str(k.def().name)?;
        }
        Ok(())
    }
}

/// Key names must never reach a log, so debug output does not show them.
impl fmt::Debug for Combo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Combo({} keys)", self.0.len())
    }
}

impl FromStr for Combo {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let s = s.trim();
        if s.is_empty() {
            return Err(t("a key combination is missing, for example `cmd+w`").into());
        }
        let mut keys = Vec::new();
        for part in s.split('+') {
            let key: Key = part.trim().to_lowercase().parse()?;
            if keys.contains(&key) {
                return Err(tf!("`{}` appears twice", key.def().name));
            }
            keys.push(key);
        }
        Ok(Self::new(keys))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combos_survive_a_round_trip() {
        for s in ["cmd+w", "ctrl+option+cmd+p", "cmd+shift+4", "f5", "cmd+minus", "right-cmd+numpad-plus"] {
            assert_eq!(s.parse::<Combo>().unwrap().to_string(), s);
        }
        assert_eq!("Command + =".parse::<Combo>().unwrap().to_string(), "cmd+equal");
    }

    #[test]
    fn bad_combos_are_rejected() {
        assert!("cmd+cmd".parse::<Combo>().is_err());
        assert!("cmd+banana".parse::<Combo>().is_err());
        assert!("".parse::<Combo>().is_err());
    }

    #[test]
    fn a_hotkey_must_not_block_typing() {
        assert!("a".parse::<Combo>().unwrap().as_hotkey().is_err());
        assert!("shift+a".parse::<Combo>().unwrap().as_hotkey().is_err());
        assert!("f13".parse::<Combo>().unwrap().as_hotkey().is_ok());
        assert!("cmd+a+b".parse::<Combo>().unwrap().as_hotkey().is_err());
        let (m, k) = "ctrl+option+cmd+p".parse::<Combo>().unwrap().as_hotkey().unwrap();
        assert_eq!((m, k.def().name), (Mods::CTRL.with(Mods::OPTION).with(Mods::CMD), "p"));
    }

    #[test]
    fn debug_output_hides_keys() {
        assert_eq!(format!("{:?}", "cmd+w".parse::<Combo>().unwrap()), "Combo(2 keys)");
    }

    #[test]
    fn names_and_codes_are_unique() {
        for (i, a) in KEYS.iter().enumerate() {
            for b in &KEYS[i + 1..] {
                assert_ne!(a.name, b.name);
                assert_ne!(a.code, b.code, "{} {}", a.name, b.name);
            }
        }
    }
}
