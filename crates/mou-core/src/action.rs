//! What a mapping can do, and its text form in the config file.

use crate::keys::Combo;
use crate::text::t;
use crate::tf;
use crate::types::{Button, Dir};
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

macro_rules! commands {
    ($($variant:ident $name:literal $title:literal $group:literal $repeatable:literal),* $(,)?) => {
        /// Actions without parameters.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Command { $($variant),* }

        impl Command {
            pub const ALL: &'static [Command] = &[$(Command::$variant),*];

            /// Name in the config file.
            pub const fn name(self) -> &'static str { match self { $(Self::$variant => $name),* } }
            /// Name in the interface.
            pub const fn title(self) -> &'static str { match self { $(Self::$variant => $title),* } }
            pub const fn group(self) -> &'static str { match self { $(Self::$variant => $group),* } }
            /// Whether it makes sense to run it once per wheel notch without a pause.
            pub const fn repeatable(self) -> bool { match self { $(Self::$variant => $repeatable),* } }
        }
    };
}

commands! {
    MissionControl "mission-control" "Mission Control" "Windows and Spaces" false,
    SpaceLeft "space-left" "Move left a space" "Windows and Spaces" false,
    SpaceRight "space-right" "Move right a space" "Windows and Spaces" false,
    AppExpose "app-expose" "App Exposé" "Windows and Spaces" false,
    ShowDesktop "show-desktop" "Show desktop" "Windows and Spaces" false,
    Launchpad "launchpad" "Show apps" "Windows and Spaces" false,
    Maximize "maximize-window" "Maximize window" "Windows and Spaces" false,
    Minimize "minimize-window" "Minimize window" "Windows and Spaces" false,
    LookUp "look-up" "Look up" "Windows and Spaces" false,
    SmartZoom "smart-zoom" "Smart zoom" "Windows and Spaces" false,
    NextApp "next-app" "Switch to the next app" "Windows and Spaces" true,
    PreviousApp "previous-app" "Switch to the previous app" "Windows and Spaces" true,
    NextWindow "next-window" "Next window of the app" "Windows and Spaces" false,
    FullScreen "full-screen" "Full screen on or off" "Windows and Spaces" false,
    HideApp "hide-app" "Hide the app" "Windows and Spaces" false,
    ZoomIn "zoom-in" "Zoom in" "Windows and Spaces" true,
    ZoomOut "zoom-out" "Zoom out" "Windows and Spaces" true,
    PinchIn "pinch-in" "Zoom in smoothly, as with two fingers" "Windows and Spaces" true,
    PinchOut "pinch-out" "Zoom out smoothly, as with two fingers" "Windows and Spaces" true,
    RotateLeft "rotate-left" "Rotate left, as with two fingers" "Windows and Spaces" true,
    RotateRight "rotate-right" "Rotate right, as with two fingers" "Windows and Spaces" true,
    GoBack "go-back" "Go back" "Tabs and pages" false,
    GoForward "go-forward" "Go forward" "Tabs and pages" false,
    NextTab "next-tab" "Next tab" "Tabs and pages" true,
    PreviousTab "previous-tab" "Previous tab" "Tabs and pages" true,
    NewTab "new-tab" "New tab" "Tabs and pages" false,
    CloseTab "close-tab" "Close the tab or window" "Tabs and pages" false,
    ReopenTab "reopen-tab" "Reopen the closed tab" "Tabs and pages" false,
    Reload "reload" "Reload the page" "Tabs and pages" false,
    PageTop "page-top" "To the start of the page" "Tabs and pages" false,
    PageEnd "page-end" "To the end of the page" "Tabs and pages" false,
    Copy "copy" "Copy" "Editing" false,
    Paste "paste" "Paste" "Editing" false,
    PastePlain "paste-plain" "Paste without the formatting" "Editing" false,
    Cut "cut" "Cut" "Editing" false,
    Undo "undo" "Undo" "Editing" true,
    Redo "redo" "Redo" "Editing" true,
    SelectAll "select-all" "Select all" "Editing" false,
    Find "find" "Find" "Editing" false,
    Save "save" "Save" "Editing" false,
    Emoji "emoji" "Emoji and symbols" "Editing" false,
    ScreenshotArea "screenshot-area" "Screenshot of an area" "Mac" false,
    ScreenshotScreen "screenshot-screen" "Screenshot of the screen" "Mac" false,
    ScreenshotTools "screenshot-tools" "Screenshot and recording tools" "Mac" false,
    Spotlight "spotlight" "Spotlight" "Mac" false,
    NotificationCenter "notification-center" "Notification Center" "Mac" false,
    LockScreen "lock-screen" "Lock the screen" "Mac" false,
    DragLock "drag-lock" "Hold the left button until the next click" "Pointer" false,
    SlowPointer "slow-pointer" "Slow the pointer" "Pointer" false,
    VolumeUp "volume-up" "Volume up" "Sound and media" true,
    VolumeDown "volume-down" "Volume down" "Sound and media" true,
    Mute "mute" "Mute" "Sound and media" false,
    PlayPause "play-pause" "Play or pause" "Sound and media" false,
    NextTrack "next-track" "Next track" "Sound and media" false,
    PreviousTrack "previous-track" "Previous track" "Sound and media" false,
    BrightnessUp "brightness-up" "Display brightness up" "Brightness" true,
    BrightnessDown "brightness-down" "Display brightness down" "Brightness" true,
    KeyboardBrightnessUp "keyboard-brightness-up" "Keyboard brightness up" "Brightness" true,
    KeyboardBrightnessDown "keyboard-brightness-down" "Keyboard brightness down" "Brightness" true,
    NextProfile "next-profile" "Next profile" "mou" false,
    PauseMou "pause-mou" "Pause mou" "mou" false,
}

impl Command {
    /// The keys that do it in nearly every app. Menus of macOS apps agree on these.
    pub const fn keys(self) -> Option<&'static str> {
        Some(match self {
            Self::ZoomIn => "cmd+equal",
            Self::ZoomOut => "cmd+minus",
            Self::FullScreen => "ctrl+cmd+f",
            Self::HideApp => "cmd+h",
            Self::NextTab => "ctrl+tab",
            Self::PreviousTab => "ctrl+shift+tab",
            Self::NewTab => "cmd+t",
            Self::CloseTab => "cmd+w",
            Self::ReopenTab => "cmd+shift+t",
            Self::Reload => "cmd+r",
            Self::PageTop => "cmd+arrow-up",
            Self::PageEnd => "cmd+arrow-down",
            Self::Copy => "cmd+c",
            Self::Paste => "cmd+v",
            Self::PastePlain => "option+shift+cmd+v",
            Self::Cut => "cmd+x",
            Self::Undo => "cmd+z",
            Self::Redo => "cmd+shift+z",
            Self::SelectAll => "cmd+a",
            Self::Find => "cmd+f",
            Self::Save => "cmd+s",
            Self::Emoji => "ctrl+cmd+space",
            Self::LockScreen => "ctrl+cmd+q",
            _ => return None,
        })
    }

    /// The trackpad gesture this belongs to, with its direction.
    pub const fn touch(self) -> Option<(Touch, f64)> {
        Some(match self {
            Self::PinchIn => (Touch::Pinch, 1.0),
            Self::PinchOut => (Touch::Pinch, -1.0),
            Self::RotateLeft => (Touch::Rotate, 1.0),
            Self::RotateRight => (Touch::Rotate, -1.0),
            _ => return None,
        })
    }
}

/// Gestures of two fingers that the wheel can stand in for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Pinch,
    Rotate,
}

/// How far a notch or a scroll action goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Distance {
    /// Whatever macOS decided.
    System,
    Lines(f64),
    Pixels(f64),
}

impl fmt::Display for Distance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System => f.write_str("system"),
            Self::Lines(n) => write!(f, "{n} lines"),
            Self::Pixels(n) => write!(f, "{n} px"),
        }
    }
}

impl FromStr for Distance {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let s = s.trim();
        if s == "system" {
            return Ok(Self::System);
        }
        let bad = || tf!("`{}` is not a distance; write `system`, `3 lines`, or `40 px`", s);
        let (number, max, make): (&str, f64, fn(f64) -> Self) =
            if let Some(n) = s.strip_suffix("lines").or_else(|| s.strip_suffix("line")) {
                (n, 100.0, Self::Lines)
            } else if let Some(n) = s.strip_suffix("px") {
                (n, 2000.0, Self::Pixels)
            } else {
                return Err(bad());
            };
        let n: f64 = number.trim().parse().map_err(|_| bad())?;
        if !(n > 0.0 && n <= max) {
            return Err(tf!("`{}`: the number must be above 0 and at most {}", s, max));
        }
        Ok(make(n))
    }
}

#[derive(Clone, PartialEq)]
pub enum Action {
    /// Do what the button does without mou. In a later rule this removes an earlier mapping.
    Default,
    /// Swallow the input.
    Nothing,
    Command(Command),
    Keys(Combo),
    Button(Button),
    DoubleClick,
    Scroll(Dir, Distance),
    /// A shell command.
    Run(Arc<str>),
    /// An app, file, or folder by its path, or a web address.
    Open(Arc<str>),
    Profile(Arc<str>),
}

impl Action {
    pub fn repeatable(&self) -> bool {
        match self {
            Self::Command(c) => c.repeatable(),
            Self::Scroll(..) => true,
            _ => false,
        }
    }

    /// The same for the interface, in its language.
    pub fn title(&self) -> &'static str {
        match self {
            Self::Default => t("As without mou"),
            Self::Nothing => t("Do nothing"),
            Self::Command(c) => t(c.title()),
            Self::Keys(_) => t("Keyboard shortcut"),
            Self::Button(_) => t("Mouse button"),
            Self::DoubleClick => t("Double click"),
            Self::Scroll(..) => t("action|Scroll"),
            Self::Run(_) => t("Shell command"),
            Self::Open(_) => t("Open an app or file"),
            Self::Profile(_) => t("Switch to profile"),
        }
    }

    /// Safe for logs: says what kind of action it is, without keys or command text.
    pub fn category(&self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Nothing => "nothing",
            Self::Command(c) => c.name(),
            Self::Keys(_) => "keyboard shortcut",
            Self::Button(_) => "mouse button",
            Self::DoubleClick => "double click",
            Self::Scroll(..) => "scroll",
            Self::Run(_) => "shell command",
            Self::Open(_) => "open",
            Self::Profile(_) => "switch profile",
        }
    }
}

impl fmt::Debug for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.category())
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Default => f.write_str("default"),
            Self::Nothing => f.write_str("nothing"),
            Self::Command(c) => f.write_str(c.name()),
            Self::Keys(k) => write!(f, "key {k}"),
            Self::Button(b) => write!(f, "button {b}"),
            Self::DoubleClick => f.write_str("double-click"),
            Self::Scroll(d, Distance::System) => write!(f, "scroll {}", d.name()),
            Self::Scroll(d, n) => write!(f, "scroll {} {n}", d.name()),
            Self::Run(c) => write!(f, "run {c}"),
            Self::Open(p) => write!(f, "open {p}"),
            Self::Profile(p) => write!(f, "profile {p}"),
        }
    }
}

impl FromStr for Action {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let s = s.trim();
        match s {
            "default" => return Ok(Self::Default),
            "nothing" => return Ok(Self::Nothing),
            "double-click" => return Ok(Self::DoubleClick),
            // Names of the first version. macOS winds only while such a key is held, so they did the same.
            "fast-forward" => return Ok(Self::Command(Command::NextTrack)),
            "rewind" => return Ok(Self::Command(Command::PreviousTrack)),
            _ => {}
        }
        if let Some(c) = Command::ALL.iter().find(|c| c.name() == s) {
            return Ok(Self::Command(*c));
        }
        let (verb, rest) = s.split_once(' ').unwrap_or((s, ""));
        let rest = rest.trim();
        match verb {
            "key" => rest.parse().map(Self::Keys),
            "button" => {
                let b: Button = rest.parse()?;
                if !b.is_standard() {
                    return Err(tf!("`{}` cannot be sent to apps", b));
                }
                Ok(Self::Button(b))
            }
            "run" if !rest.is_empty() => Ok(Self::Run(rest.into())),
            "run" => Err(t("`run` needs a command, for example `run open -a Safari`").into()),
            "open" if rest.starts_with(['/', '~']) || rest.contains("://") => Ok(Self::Open(rest.into())),
            "open" => {
                Err(t("`open` needs a path or a web address, for example `open /Applications/Safari.app`")
                    .into())
            }
            "profile" if !rest.is_empty() => Ok(Self::Profile(rest.into())),
            "profile" => Err(t("`profile` needs a profile name").into()),
            "scroll" => {
                let (d, n) = rest.split_once(' ').unwrap_or((rest, "system"));
                let dir = Dir::parse(d)
                    .ok_or_else(|| tf!("`{}`: write `scroll up`, `down`, `left`, or `right`", s))?;
                Ok(Self::Scroll(dir, n.parse()?))
            }
            _ => Err(tf!(
                "unknown action `{}`; examples: `mission-control`, `key cmd+w`, `button back`, `scroll up 3 lines`, `run open -a Safari`",
                verb
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_survive_a_round_trip() {
        let mut all: Vec<String> = Command::ALL.iter().map(|c| c.name().to_string()).collect();
        all.extend(
            [
                "default",
                "nothing",
                "double-click",
                "key cmd+shift+4",
                "button back",
                "button button7",
                "scroll up",
                "scroll left 32 px",
                "scroll down 2.5 lines",
                "run open -a 'Mission Control' && echo hi",
                "profile Gaming at home",
                "open /Applications/Safari.app",
                "open ~/Documents/My Plan.txt",
                "open https://example.com/?a=b c",
            ]
            .map(String::from),
        );
        for s in all {
            assert_eq!(s.parse::<Action>().unwrap().to_string(), s);
        }
    }

    #[test]
    fn bad_actions_explain_themselves() {
        for s in [
            "",
            "run",
            "profile",
            "key",
            "button 99",
            "button control-0x00c3",
            "scroll sideways",
            "scroll up 0 px",
            "scroll up -3 lines",
            "explode",
            "open",
            "open Safari",
            "scroll up nan px",
        ] {
            assert!(s.parse::<Action>().is_err(), "{s}");
        }
    }

    #[test]
    fn the_keys_of_commands_exist() {
        for c in Command::ALL {
            if let Some(k) = c.keys() {
                assert_eq!(k.parse::<Combo>().unwrap().to_string(), k);
            }
        }
    }

    #[test]
    fn debug_output_hides_keys_and_commands() {
        assert_eq!(format!("{:?}", "run rm secret".parse::<Action>().unwrap()), "shell command");
        assert_eq!(format!("{:?}", "key cmd+w".parse::<Action>().unwrap()), "keyboard shortcut");
    }
}
