//! Small value types shared by the whole core.

use crate::tf;
use std::fmt;
use std::str::FromStr;

/// Monotonic time in nanoseconds.
pub type Ns = u64;

pub const MS: Ns = 1_000_000;
pub const SEC: Ns = 1_000_000_000;

/// Runtime identity of a pointing device: its HID registry ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn distance(self, other: Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x < self.x + self.w && p.y >= self.y && p.y < self.y + self.h
    }
}

/// The four modifier keys mou reacts to.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Mods(pub u8);

impl Mods {
    pub const NONE: Self = Self(0);
    pub const CMD: Self = Self(1);
    pub const SHIFT: Self = Self(2);
    pub const OPTION: Self = Self(4);
    pub const CTRL: Self = Self(8);
    /// In the order macOS shows them.
    pub const ALL: [(Self, &'static str); 4] =
        [(Self::CTRL, "ctrl"), (Self::OPTION, "option"), (Self::SHIFT, "shift"), (Self::CMD, "cmd")];

    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub const fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn parse_one(word: &str) -> Option<Self> {
        Some(match word {
            "cmd" | "command" => Self::CMD,
            "shift" => Self::SHIFT,
            "option" | "opt" | "alt" => Self::OPTION,
            "ctrl" | "control" => Self::CTRL,
            _ => return None,
        })
    }
}

impl fmt::Display for Mods {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for (m, name) in Self::ALL {
            if self.has(m) {
                if !first {
                    f.write_str("+")?;
                }
                f.write_str(name)?;
                first = false;
            }
        }
        Ok(())
    }
}

impl fmt::Debug for Mods {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Mods({self})")
    }
}

/// A button. 0 to 31 are ordinary mouse buttons as macOS numbers them. Higher numbers are controls that
/// only a hardware driver can see; the low 16 bits are the driver's own control number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Button(pub u32);

impl Button {
    pub const LEFT: Self = Self(0);
    pub const RIGHT: Self = Self(1);
    pub const MIDDLE: Self = Self(2);
    pub const BACK: Self = Self(3);
    pub const FORWARD: Self = Self(4);
    const SPECIAL: u32 = 0x1_0000;

    pub const fn special(control: u16) -> Self {
        Self(Self::SPECIAL | control as u32)
    }

    pub const fn control(self) -> Option<u16> {
        if self.0 & Self::SPECIAL != 0 { Some((self.0 & 0xffff) as u16) } else { None }
    }

    /// Whether macOS can deliver this button to an app.
    pub const fn is_standard(self) -> bool {
        self.0 < 32
    }
}

impl fmt::Display for Button {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::LEFT => f.write_str("left"),
            Self::RIGHT => f.write_str("right"),
            Self::MIDDLE => f.write_str("middle"),
            Self::BACK => f.write_str("back"),
            Self::FORWARD => f.write_str("forward"),
            b => match b.control() {
                Some(c) => write!(f, "control-0x{c:04x}"),
                // People count buttons from 1.
                None => write!(f, "button{}", b.0 + 1),
            },
        }
    }
}

impl FromStr for Button {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        Ok(match s {
            "left" => Self::LEFT,
            "right" => Self::RIGHT,
            "middle" => Self::MIDDLE,
            "back" => Self::BACK,
            "forward" => Self::FORWARD,
            _ => {
                if let Some(hex) = s.strip_prefix("control-0x") {
                    let c = u16::from_str_radix(hex, 16)
                        .map_err(|_| tf!("`{}` is not a valid hardware control", s))?;
                    return Ok(Self::special(c));
                }
                let n: Option<u32> = s.strip_prefix("button").and_then(|n| n.parse().ok());
                match n {
                    Some(n @ 1..=32) => Self(n - 1),
                    Some(_) => return Err(tf!("`{}`: button numbers go from 1 to 32", s)),
                    None => {
                        return Err(tf!(
                            "unknown button `{}`; use left, right, middle, back, forward, or button6 to button32",
                            s
                        ));
                    }
                }
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    pub const ALL: [Self; 4] = [Self::Up, Self::Down, Self::Left, Self::Right];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.name() == s)
    }

    /// Direction of a wheel movement. CoreGraphics counts up and left as positive.
    pub fn of_wheel(vertical: f64, horizontal: f64) -> Option<Self> {
        if vertical == 0.0 && horizontal == 0.0 {
            None
        } else if vertical.abs() >= horizontal.abs() {
            Some(if vertical > 0.0 { Self::Up } else { Self::Down })
        } else {
            Some(if horizontal > 0.0 { Self::Left } else { Self::Right })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    Mouse,
    Trackpad,
}

impl DeviceKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Mouse => "mouse",
            Self::Trackpad => "trackpad",
        }
    }
}

/// What mou knows about a connected device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub kind: DeviceKind,
    pub vendor: u32,
    pub product: u32,
    pub name: String,
    pub serial: Option<String>,
    /// Bus position. Tells two identical devices apart while they are connected, nothing more.
    pub location: Option<u64>,
    pub transport: String,
    pub buttons: Option<u32>,
}

/// What mou knows about an app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppInfo {
    pub bundle_id: String,
    pub name: String,
    pub path: String,
}
