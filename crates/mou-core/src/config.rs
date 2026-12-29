//! The config file: its shape, validation, and how the interface writes back to it.

mod edit;
mod parse;

pub use edit::{render, update_text};
pub use parse::{ConfigError, parse};

use crate::action::{Action, Command, Distance};
use crate::keys::Combo;
use crate::text::t;
use crate::tf;
use crate::trigger::{Input, Trigger};
use crate::types::{AppInfo, Button, DeviceInfo, DeviceKind, Mods};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

pub const VERSION: u32 = 1;
pub const DEFAULT_PANIC_SHORTCUT: &str = "ctrl+option+cmd+p";

/// Reads and writes a type as the string its `Display` and `FromStr` define.
macro_rules! as_string {
    ($($t:ty),*) => {$(
        impl Serialize for $t {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_str(self)
            }
        }
        impl<'de> Deserialize<'de> for $t {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                String::deserialize(d)?.parse().map_err(D::Error::custom)
            }
        }
    )*};
}
as_string!(Trigger, Action, Distance, Combo, Button, ModifierAction, MoveScroll);

/// Values from a later rule replace or refine values from an earlier one.
pub trait Merge: Clone {
    fn merge(&mut self, later: &Self);
}

fn merge_option<T: Merge>(target: &mut Option<T>, later: &Option<T>) {
    match (target.as_mut(), later) {
        (_, None) => {}
        (Some(t), Some(l)) => t.merge(l),
        (None, Some(l)) => *target = Some(l.clone()),
    }
}

macro_rules! replace_on_merge {
    ($($t:ty),*) => {$(impl Merge for $t { fn merge(&mut self, later: &Self) { *self = later.clone(); } })*};
}
replace_on_merge!(
    bool,
    u32,
    f64,
    OrSystem,
    Distance,
    Smoothing,
    Feel,
    ModifierAction,
    MoveScroll,
    DebounceMode,
    BackForward,
    AutoScrollMode,
    Trigger,
    Vec<Button>
);

/// Declares a group of optional settings that merges field by field.
macro_rules! layer {
    ($(#[$doc:meta])* $name:ident { $($(#[$fm:meta])* $field:ident: $t:ty),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
        pub struct $name {
            $($(#[$fm])* #[serde(skip_serializing_if = "Option::is_none")] pub $field: Option<$t>,)*
        }
        impl Merge for $name {
            fn merge(&mut self, later: &Self) {
                $(merge_option(&mut self.$field, &later.$field);)*
            }
        }
    };
}

/// An optional number between `LO` and `HI` thousandths.
fn num<'de, const LO: i64, const HI: i64, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    let v = f64::deserialize(d)?;
    check_range::<LO, HI>(v).map(Some).map_err(D::Error::custom)
}

fn check_range<const LO: i64, const HI: i64>(v: f64) -> Result<f64, String> {
    let (lo, hi) = (LO as f64 / 1000.0, HI as f64 / 1000.0);
    if v >= lo && v <= hi {
        Ok(v)
    } else {
        Err(tf!("{} is out of range; use a number from {} to {}", v, lo, hi))
    }
}

fn int<'de, const LO: i64, const HI: i64, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    let v = i64::deserialize(d)?;
    if (LO..=HI).contains(&v) {
        Ok(Some(v as u32))
    } else {
        Err(D::Error::custom(tf!("{} is out of range; use a whole number from {} to {}", v, LO, HI)))
    }
}

/// A number, or `"system"` to leave the value alone (useful to undo an earlier rule).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OrSystem {
    System,
    Value(f64),
}

impl OrSystem {
    pub fn value(self) -> Option<f64> {
        match self {
            Self::System => None,
            Self::Value(v) => Some(v),
        }
    }
}

impl Serialize for OrSystem {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::System => s.serialize_str("system"),
            Self::Value(v) => s.serialize_f64(*v),
        }
    }
}

fn or_system<'de, const LO: i64, const HI: i64, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<OrSystem>, D::Error> {
    struct V<const LO: i64, const HI: i64>;
    impl<const LO: i64, const HI: i64> serde::de::Visitor<'_> for V<LO, HI> {
        type Value = OrSystem;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a number or \"system\"")
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<OrSystem, E> {
            if v == "system" {
                Ok(OrSystem::System)
            } else {
                Err(E::custom(tf!("`{}` is not allowed; use a number or \"system\"", v)))
            }
        }
        fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<OrSystem, E> {
            check_range::<LO, HI>(v).map(OrSystem::Value).map_err(E::custom)
        }
        fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<OrSystem, E> {
            self.visit_f64(v as f64)
        }
    }
    d.deserialize_any(V::<LO, HI>).map(Some)
}

macro_rules! choices {
    ($(#[$doc:meta])* $name:ident { $($variant:ident $text:literal $title:literal),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename = $text)] $variant),* }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];
            pub const fn title(self) -> &'static str { match self { $(Self::$variant => $title),* } }
        }
    };
}

choices! {
    /// The character of smooth scrolling. [`Smoothing::feel`] has the numbers that belong to it.
    Smoothing {
        Off "off" "Off",
        EaseInOut "ease-in-out" "Ease In Out", EaseIn "ease-in" "Ease In", EaseOut "ease-out" "Ease Out",
        Linear "linear" "Linear", Quadratic "quadratic" "Quadratic", Cubic "cubic" "Cubic",
        Quartic "quartic" "Quartic", EaseOutCubic "ease-out-cubic" "Ease Out Cubic",
        EaseInOutCubic "ease-in-out-cubic" "Ease In Out Cubic", EaseOutQuartic "ease-out-quartic" "Ease Out Quartic",
        EaseInOutQuartic "ease-in-out-quartic" "Ease In Out Quartic", Smooth "smooth" "preset|Smooth",
        Custom "custom" "Custom",
    }
}
choices! {
    DebounceMode { Fast "fast" "Fast: ignore bounces, no delay", Steady "steady" "Steady: also hides short breaks while holding" }
}
choices! {
    BackForward { Off "off" "Off", Both "both" "Back and forward", Back "back" "Back only", Forward "forward" "Forward only" }
}
choices! {
    /// What moving the mouse with a button held does all the time, not only once.
    DragMode { Spaces "spaces" "Spaces and Mission Control, following the hand" }
}
choices! {
    AutoScrollMode { Hold "hold" "While the button is held", Toggle "toggle" "Click to start and stop", Both "both" "Hold or click" }
}

choices! {
    /// The language of the interface.
    Language { System "system" "As macOS", English "en" "English", Vietnamese "vi" "Tiếng Việt" }
}

choices! {
    UpdateInterval { Daily "daily" "Daily", Weekly "weekly" "Weekly", Monthly "monthly" "Monthly" }
}

impl UpdateInterval {
    /// A month between checks is 30 days.
    pub const fn seconds(self) -> u64 {
        let days = match self {
            Self::Daily => 1,
            Self::Weekly => 7,
            Self::Monthly => 30,
        };
        days * 24 * 60 * 60
    }
}

/// Names of the first version of mou, for files and saved versions from then.
fn smoothing<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Smoothing>, D::Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "lowercase")]
    enum Old {
        Precise,
        Snappy,
        Balanced,
        Fluid,
        Glide,
    }
    let text = String::deserialize(d)?;
    let from = || serde::de::value::StrDeserializer::<D::Error>::new(&text);
    Ok(Some(match Old::deserialize(from()) {
        Ok(Old::Precise) => Smoothing::Linear,
        Ok(Old::Snappy) => Smoothing::EaseOutQuartic,
        Ok(Old::Balanced) => Smoothing::EaseInOut,
        Ok(Old::Fluid | Old::Glide) => Smoothing::Smooth,
        Err(_) => Smoothing::deserialize(from())?,
    }))
}

/// Accepts what an older mou wrote and forgets it.
fn retired<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    serde::de::IgnoredAny::deserialize(d).map(|_| None)
}

/// What a modifier key does to the wheel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModifierAction {
    /// The app sees the modifier as usual.
    Default,
    /// Scroll as if the key were not pressed.
    Ignore,
    /// Swap vertical and horizontal.
    SwitchAxis,
    Speed(f64),
    /// Command-plus and Command-minus.
    Zoom,
    /// Zoom, but turning the wheel up zooms out.
    ZoomReversed,
    /// The trackpad's pinch gesture.
    Pinch,
    PinchReversed,
    /// The trackpad's rotation with two fingers.
    Rotate,
    RotateReversed,
}

impl fmt::Display for ModifierAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Default => f.write_str("default"),
            Self::Ignore => f.write_str("ignore"),
            Self::SwitchAxis => f.write_str("switch-axis"),
            Self::Speed(x) => write!(f, "speed {x}"),
            Self::Zoom => f.write_str("zoom"),
            Self::ZoomReversed => f.write_str("zoom-reversed"),
            Self::Pinch => f.write_str("pinch"),
            Self::PinchReversed => f.write_str("pinch-reversed"),
            Self::Rotate => f.write_str("rotate"),
            Self::RotateReversed => f.write_str("rotate-reversed"),
        }
    }
}

impl FromStr for ModifierAction {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        Ok(match s.trim() {
            "default" => Self::Default,
            "ignore" => Self::Ignore,
            "switch-axis" => Self::SwitchAxis,
            "zoom" => Self::Zoom,
            "zoom-reversed" => Self::ZoomReversed,
            "pinch" => Self::Pinch,
            "pinch-reversed" => Self::PinchReversed,
            "rotate" => Self::Rotate,
            "rotate-reversed" => Self::RotateReversed,
            other => {
                let x = other.strip_prefix("speed ").and_then(|x| x.trim().parse().ok()).ok_or_else(|| {
                    tf!("`{}` is not allowed; use default, ignore, switch-axis, zoom, zoom-reversed, pinch, pinch-reversed, rotate, rotate-reversed, or `speed 3`", other)
                })?;
                Self::Speed(check_range::<10, 20_000>(x)?)
            }
        })
    }
}

/// When pointer movement scrolls instead of moving the pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoveScroll {
    Off,
    Always,
    /// While these buttons (and modifiers) are held.
    Hold(Trigger),
}

impl fmt::Display for MoveScroll {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Off => f.write_str("off"),
            Self::Always => f.write_str("always"),
            Self::Hold(t) => write!(f, "{t}"),
        }
    }
}

impl FromStr for MoveScroll {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        Ok(match s.trim() {
            "off" => Self::Off,
            "always" => Self::Always,
            other => Self::Hold(single_button(other.parse()?)?),
        })
    }
}

fn single_button(t: Trigger) -> Result<Trigger, String> {
    if t.hold.is_empty() && t.buttons().len() == 1 {
        Ok(t)
    } else {
        Err(tf!(
            "`{}`: use one button, with modifier keys if you like, for example `back` or `cmd+middle`",
            t
        ))
    }
}

fn trigger_single<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Trigger>, D::Error> {
    single_button(Trigger::deserialize(d)?).map(Some).map_err(D::Error::custom)
}

/// The four numbers of smooth scrolling. Their ranges and meaning fit imported settings, so that
/// people can take theirs along.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Feel {
    /// How fast the page follows the wheel.
    #[serde(deserialize_with = "feel_num::<2_000, _>")]
    pub response: f64,
    #[serde(deserialize_with = "feel_num::<8_000, _>")]
    pub speed: f64,
    /// How much more a fast wheel counts. 0: as much as it says, no more.
    #[serde(deserialize_with = "feel_num::<8_000, _>")]
    pub acceleration: f64,
    /// How long the page runs on. 0: not at all.
    #[serde(deserialize_with = "feel_num::<8_000, _>")]
    pub inertia: f64,
}

fn feel_num<'de, const HI: i64, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    check_range::<0, HI>(f64::deserialize(d)?).map_err(D::Error::custom)
}

impl Smoothing {
    /// The numbers a character starts with.
    pub const fn feel(self) -> Feel {
        let (response, speed, acceleration, inertia) = match self {
            Self::Off | Self::EaseInOut => (0.68, 1.02, 1.10, 0.74),
            Self::EaseIn => (0.38, 0.92, 0.86, 1.00),
            Self::EaseOut => (0.88, 1.02, 0.94, 0.42),
            Self::Linear => (0.92, 1.00, 0.78, 0.44),
            Self::Quadratic => (0.58, 1.04, 1.18, 0.72),
            Self::Cubic => (0.54, 1.08, 1.24, 0.76),
            Self::Quartic => (0.48, 1.12, 1.32, 0.82),
            Self::EaseOutCubic => (0.94, 1.06, 0.92, 0.42),
            Self::EaseInOutCubic => (0.62, 1.06, 1.20, 0.78),
            Self::EaseOutQuartic => (0.98, 1.10, 0.90, 0.38),
            Self::EaseInOutQuartic => (0.56, 1.10, 1.28, 0.82),
            Self::Smooth => (0.80, 1.00, 0.88, 0.92),
            Self::Custom => (0.68, 1.00, 1.00, 0.80),
        };
        Feel { response, speed, acceleration, inertia }
    }
}

layer! {
    AxisLayer {
        reverse: bool,
        distance: Distance,
        #[serde(deserialize_with = "num::<10, 20_000, _>")]
        speed: f64,
        #[serde(deserialize_with = "num::<0, 10_000, _>")]
        acceleration: f64,
        /// Takes the place of distance, speed, and acceleration.
        #[serde(deserialize_with = "smoothing")]
        smooth: Smoothing,
        /// Own numbers instead of those that belong to `smooth`.
        feel: Feel,
        #[serde(deserialize_with = "retired")]
        curve: bool,
    }
}
layer! {
    ModifierLayer {
        cmd: ModifierAction,
        shift: ModifierAction,
        option: ModifierAction,
        ctrl: ModifierAction,
    }
}
layer! {
    ScrollLayer {
        vertical: AxisLayer,
        horizontal: AxisLayer,
        /// Smooth scrolling lets pages bounce at their ends, as a trackpad does.
        elastic: bool,
        modifiers: ModifierLayer,
    }
}
layer! {
    PointerLayer {
        #[serde(deserialize_with = "or_system::<0, 1_000, _>")]
        speed: OrSystem,
        #[serde(deserialize_with = "or_system::<0, 20_000, _>")]
        acceleration: OrSystem,
        /// Acceleration off: the pointer moves in proportion to the hand.
        linear: bool,
        focus_follows_pointer: bool,
        #[serde(deserialize_with = "int::<0, 5_000, _>")]
        focus_delay_ms: u32,
        focus_raise: bool,
        move_to_scroll: MoveScroll,
        #[serde(deserialize_with = "num::<50, 20_000, _>")]
        move_to_scroll_speed: f64,
        move_to_scroll_reverse: bool,
        /// Part of the normal speed that is left while `slow-pointer` is on.
        #[serde(deserialize_with = "num::<50, 1_000, _>")]
        slow_factor: f64,
    }
}
layer! {
    AutoScrollLayer {
        enabled: bool,
        #[serde(deserialize_with = "trigger_single")]
        trigger: Trigger,
        mode: AutoScrollMode,
        #[serde(deserialize_with = "num::<50, 20_000, _>")]
        speed: f64,
        /// Move the page with the pointer instead of moving the view toward it.
        reverse: bool,
        /// In click mode, let links and buttons keep their normal click.
        spare_links: bool,
    }
}
layer! {
    ButtonLayer {
        swap_left_right: bool,
        #[serde(deserialize_with = "int::<0, 500, _>")]
        debounce_ms: u32,
        debounce_mode: DebounceMode,
        debounce_buttons: Vec<Button>,
        back_forward: BackForward,
        #[serde(deserialize_with = "int::<100, 3_000, _>")]
        long_press_ms: u32,
        #[serde(deserialize_with = "int::<100, 1_000, _>")]
        double_press_ms: u32,
        #[serde(deserialize_with = "int::<10, 400, _>")]
        swipe_distance: u32,
        swipe_locks_pointer: bool,
        auto_scroll: AutoScrollLayer,
        map: Mappings,
    }
}
layer! {
    /// Settings stored in the mouse itself. Only used by devices whose driver supports them.
    HardwareLayer {
        #[serde(deserialize_with = "int::<50, 64_000, _>")]
        dpi: u32,
        high_resolution_wheel: bool,
    }
}

/// What one trigger does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawMapping", rename_all = "kebab-case")]
pub struct Mapping {
    pub trigger: Trigger,
    /// Starts when the button goes down and lasts until it is released.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub press: Option<Action>,
    /// Do `press` again and again while the button is held.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub repeat: bool,
    /// A short press.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub click: Option<Action>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub long: Option<Action>,
    /// The second of two quick presses. The short press then has to wait a moment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub double: Option<Action>,
    /// Moving the mouse with the button held.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drag: Option<DragMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swipe_up: Option<Action>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swipe_down: Option<Action>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swipe_left: Option<Action>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swipe_right: Option<Action>,
    /// For a wheel trigger.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawMapping {
    trigger: Trigger,
    press: Option<Action>,
    #[serde(default)]
    repeat: bool,
    click: Option<Action>,
    long: Option<Action>,
    double: Option<Action>,
    drag: Option<DragMode>,
    swipe_up: Option<Action>,
    swipe_down: Option<Action>,
    swipe_left: Option<Action>,
    swipe_right: Option<Action>,
    action: Option<Action>,
}

impl TryFrom<RawMapping> for Mapping {
    type Error = String;

    fn try_from(r: RawMapping) -> Result<Self, String> {
        let m = Self {
            trigger: r.trigger,
            press: r.press,
            repeat: r.repeat,
            click: r.click,
            long: r.long,
            double: r.double,
            drag: r.drag,
            swipe_up: r.swipe_up,
            swipe_down: r.swipe_down,
            swipe_left: r.swipe_left,
            swipe_right: r.swipe_right,
            action: r.action,
        };
        m.check()?;
        Ok(m)
    }
}

impl Mapping {
    pub fn new(trigger: Trigger) -> Self {
        Self {
            trigger,
            press: None,
            repeat: false,
            click: None,
            long: None,
            double: None,
            drag: None,
            swipe_up: None,
            swipe_down: None,
            swipe_left: None,
            swipe_right: None,
            action: None,
        }
    }

    pub fn swipes(&self) -> [&Option<Action>; 4] {
        [&self.swipe_up, &self.swipe_down, &self.swipe_left, &self.swipe_right]
    }

    pub fn has_swipe(&self) -> bool {
        self.swipes().iter().any(|s| s.is_some())
    }

    fn slots(&mut self) -> [&mut Option<Action>; 9] {
        [
            &mut self.press,
            &mut self.click,
            &mut self.long,
            &mut self.double,
            &mut self.swipe_up,
            &mut self.swipe_down,
            &mut self.swipe_left,
            &mut self.swipe_right,
            &mut self.action,
        ]
    }

    /// Whether everything `part` does is in here as well.
    pub fn contains(&self, part: &Self) -> bool {
        let (mut all, mut part) = (self.clone(), part.clone());
        let same = part.drag.is_none() || part.drag == all.drag;
        same && all.slots().into_iter().zip(part.slots()).all(|(a, p)| p.is_none() || a == p)
    }

    /// This mapping with everything `part` does. What cannot live together with that goes.
    #[must_use]
    pub fn with(&self, part: &Self) -> Self {
        let (mut all, mut p) = (self.clone(), part.clone());
        all.slots().into_iter().zip(p.slots()).for_each(|(a, p)| {
            if p.is_some() {
                a.clone_from(p);
            }
        });
        all.drag = part.drag.or(all.drag);
        if part.drag.is_some() {
            (all.swipe_up, all.swipe_down, all.swipe_left, all.swipe_right) = Default::default();
        } else if part.has_swipe() {
            all.drag = None;
        }
        if all.check().is_ok() { all } else { part.clone() }
    }

    /// What is left without `part`, if anything.
    pub fn without(&self, part: &Self) -> Option<Self> {
        let (mut all, mut p) = (self.clone(), part.clone());
        all.slots().into_iter().zip(p.slots()).for_each(|(a, p)| {
            if p.is_some() && a == p {
                *a = None;
            }
        });
        if part.drag.is_some() {
            all.drag = None;
        }
        all.repeat &= all.press.is_some();
        all.check().is_ok().then_some(all)
    }

    /// Every action in it.
    pub fn actions(&self) -> impl Iterator<Item = &Action> {
        let rest = [&self.press, &self.click, &self.long, &self.double, &self.action];
        rest.into_iter().chain(self.swipes()).flatten()
    }

    /// Whether anything but `press` is set.
    pub fn has_gesture(&self) -> bool {
        [&self.click, &self.long, &self.double].iter().any(|a| a.is_some())
            || self.drag.is_some()
            || self.has_swipe()
    }

    pub fn check(&self) -> Result<(), String> {
        self.trigger.check()?;
        let t = &self.trigger;
        let gestures = self.has_gesture();
        match t.input {
            Input::Wheel(_) => {
                if self.press.is_some() || self.repeat || gestures {
                    return Err(tf!("`{}` is a wheel trigger, so it takes only `action`", t));
                }
                if self.action.is_none() {
                    return Err(tf!("`{}` has no `action`", t));
                }
            }
            Input::Buttons(_) => {
                if self.action.is_some() {
                    return Err(tf!(
                        "`{}` is a button; use `press`, `click`, `double`, `long`, `drag`, or `swipe-…` instead of `action`",
                        t
                    ));
                }
                if self.press.is_none() && !gestures {
                    return Err(tf!(
                        "`{}` does nothing; add `press`, `click`, `double`, `long`, `drag`, or `swipe-…`",
                        t
                    ));
                }
                if self.press.is_some() && gestures {
                    return Err(tf!(
                        "`{}`: `press` acts at once, so it cannot be combined with other gestures of the button",
                        t
                    ));
                }
                if self.drag.is_some() && self.has_swipe() {
                    return Err(tf!("`{}`: `drag` and `swipe-…` both use the movement, so choose one", t));
                }
                if self.double.is_some() && t.buttons().len() > 1 {
                    return Err(tf!("`{}`: `double` works with one button, not with several", t));
                }
                if self.repeat && self.press.is_none() {
                    return Err(tf!("`{}`: `repeat` needs `press`", t));
                }
            }
        }
        Ok(())
    }
}

/// Mappings of one rule, at most one per trigger.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Mappings(pub Vec<Mapping>);

impl<'de> Deserialize<'de> for Mappings {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let list = Vec::<Mapping>::deserialize(d)?;
        for (i, m) in list.iter().enumerate() {
            if list[..i].iter().any(|o| o.trigger == m.trigger) {
                return Err(D::Error::custom(tf!("`{}` is mapped twice in this rule", m.trigger)));
            }
        }
        Ok(Self(list))
    }
}

impl Merge for Mappings {
    fn merge(&mut self, later: &Self) {
        for m in &later.0 {
            match self.0.iter_mut().find(|o| o.trigger == m.trigger) {
                Some(old) => *old = m.clone(),
                None => self.0.push(m.clone()),
            }
        }
    }
}

/// Which device a rule is for. Every given field must match.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct DeviceMatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<DeviceKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vendor: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
    /// USB position, only useful for two identical mice without serial numbers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u32>,
}

impl Serialize for DeviceKind {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for DeviceKind {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match String::deserialize(d)?.as_str() {
            "mouse" => Ok(Self::Mouse),
            "trackpad" => Ok(Self::Trackpad),
            other => Err(D::Error::custom(tf!("unknown device kind `{}`; use mouse or trackpad", other))),
        }
    }
}

impl DeviceMatch {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Matches exactly this device model, and this unit if it has a serial number.
    pub fn exactly(d: &DeviceInfo) -> Self {
        Self {
            kind: None,
            vendor: Some(d.vendor),
            product: Some(d.product),
            name: Some(d.name.clone()),
            serial: d.serial.clone(),
            port: None,
        }
    }

    pub fn matches(&self, d: &DeviceInfo) -> bool {
        self.kind.is_none_or(|k| k == d.kind)
            && self.vendor.is_none_or(|v| v == d.vendor)
            && self.product.is_none_or(|p| p == d.product)
            && self.name.as_ref().is_none_or(|n| *n == d.name)
            && self.serial.as_ref().is_none_or(|s| Some(s) == d.serial.as_ref())
            && self.port.is_none_or(|p| Some(u64::from(p)) == d.location)
    }
}

/// Matches an app by bundle ID (`com.apple.Safari`, `com.example.*`), by path, or by process name.
pub fn app_matches(pattern: &str, app: &AppInfo) -> bool {
    if let Some(path) = pattern.strip_suffix('/').or(pattern.starts_with('/').then_some(pattern)) {
        return app.path == path || app.path.strip_prefix(path).is_some_and(|r| r.starts_with('/'));
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return app.bundle_id.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(prefix));
    }
    app.bundle_id.eq_ignore_ascii_case(pattern) || app.name == pattern
}

/// One string or a list of strings.
fn one_or_many<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    struct V;
    impl<'de> serde::de::Visitor<'de> for V {
        type Value = Vec<String>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a string or a list of strings")
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Vec<String>, E> {
            if v.trim().is_empty() {
                Err(E::custom(t("this must not be empty")))
            } else {
                Ok(vec![v.to_string()])
            }
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut a: A) -> Result<Vec<String>, A::Error> {
            let mut out = Vec::new();
            while let Some(s) = a.next_element::<String>()? {
                if s.trim().is_empty() {
                    return Err(A::Error::custom(t("this must not be empty")));
                }
                out.push(s);
            }
            Ok(out)
        }
    }
    d.deserialize_any(V)
}

/// Conditions of a rule. An empty condition always holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct When {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(skip_serializing_if = "DeviceMatch::is_empty")]
    pub device: DeviceMatch,
    #[serde(deserialize_with = "one_or_many", skip_serializing_if = "Vec::is_empty")]
    pub app: Vec<String>,
    #[serde(deserialize_with = "one_or_many", skip_serializing_if = "Vec::is_empty")]
    pub display: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Rule {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "Clone::clone")]
    pub enabled: bool,
    /// Ignore the rules above. A rule with only this turns mou off where it applies.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub start_over: bool,
    pub when: When,
    pub scroll: ScrollLayer,
    pub pointer: PointerLayer,
    pub buttons: ButtonLayer,
    pub hardware: HardwareLayer,
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            name: String::new(),
            enabled: true,
            start_over: false,
            when: When::default(),
            scroll: ScrollLayer::default(),
            pointer: PointerLayer::default(),
            buttons: ButtonLayer::default(),
            hardware: HardwareLayer::default(),
        }
    }
}

impl When {
    /// Every mouse, but no trackpad.
    pub fn mice() -> Self {
        Self {
            device: DeviceMatch { kind: Some(DeviceKind::Mouse), ..Default::default() },
            ..Default::default()
        }
    }

    pub fn mice_in(app: &str) -> Self {
        Self { app: vec![app.into()], ..Self::mice() }
    }
}

impl Rule {
    /// Does nothing but keep the rules above away.
    pub fn is_off_switch(&self) -> bool {
        let empty = Self {
            name: self.name.clone(),
            enabled: self.enabled,
            start_over: true,
            when: self.when.clone(),
            ..Default::default()
        };
        *self == empty
    }

    /// Drops groups without any setting, so that they do not appear in the file.
    pub fn tidy(&mut self) {
        fn drop_empty<T: Default + PartialEq>(o: &mut Option<T>) {
            o.take_if(|v| *v == T::default());
        }
        drop_empty(&mut self.scroll.vertical);
        drop_empty(&mut self.scroll.horizontal);
        drop_empty(&mut self.scroll.modifiers);
        drop_empty(&mut self.buttons.auto_scroll);
        drop_empty(&mut self.buttons.map);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Profile {
    #[serde(deserialize_with = "non_empty")]
    pub name: String,
    /// Activate while one of these apps is in front.
    #[serde(default, deserialize_with = "one_or_many", skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<String>,
    #[serde(default, deserialize_with = "hotkey", skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<Combo>,
}

fn non_empty<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let s = String::deserialize(d)?;
    if s.trim().is_empty() || s.trim() != s {
        return Err(D::Error::custom(t("the name must not be empty or start or end with a space")));
    }
    Ok(s)
}

fn hotkey<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Combo>, D::Error> {
    let c = Combo::deserialize(d)?;
    c.as_hotkey().map_err(D::Error::custom)?;
    Ok(Some(c))
}

fn required_hotkey<'de, D: Deserializer<'de>>(d: D) -> Result<Combo, D::Error> {
    hotkey(d).map(|c| c.expect("hotkey never returns None"))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct General {
    #[serde(deserialize_with = "required_hotkey")]
    pub panic_shortcut: Combo,
    /// How many earlier versions of this file to keep.
    #[serde(deserialize_with = "history_count")]
    pub keep_versions: u32,
    /// Change scroll events that other programs post, such as remote-control tools.
    pub change_synthetic_events: bool,
    pub language: Language,
    /// Without the icon, opening mou again shows its window.
    pub menu_bar_icon: bool,
    pub check_updates: bool,
    pub update_interval: UpdateInterval,
    pub install_updates: bool,
}

fn history_count<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    int::<1, 500, D>(d).map(Option::unwrap_or_default)
}

impl Default for General {
    fn default() -> Self {
        Self {
            panic_shortcut: DEFAULT_PANIC_SHORTCUT.parse().expect("the default shortcut is valid"),
            keep_versions: 50,
            change_synthetic_events: false,
            language: Language::System,
            menu_bar_icon: true,
            check_updates: true,
            update_interval: UpdateInterval::Weekly,
            install_updates: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct Config {
    #[serde(deserialize_with = "version")]
    pub version: u32,
    pub general: General,
    #[serde(rename = "profile")]
    pub profiles: Vec<Profile>,
    #[serde(rename = "rule")]
    pub rules: Vec<Rule>,
}

fn version<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    match i64::deserialize(d)? {
        1 => Ok(VERSION),
        v => Err(D::Error::custom(tf!("version {} is not supported; this mou reads version {}", v, VERSION))),
    }
}

impl Default for Config {
    fn default() -> Self {
        Self { version: VERSION, general: General::default(), profiles: vec![], rules: vec![] }
    }
}

impl Config {
    /// What a first start gets: a rule for all mice. Its only setting makes the side buttons work in apps
    /// that ignore them, such as Safari and the Finder.
    pub fn starter() -> Self {
        let buttons = ButtonLayer { back_forward: Some(BackForward::Both), ..Default::default() };
        let rule = Rule { name: t("All mice").into(), when: When::mice(), buttons, ..Default::default() };
        Self { rules: vec![rule], ..Default::default() }
    }

    /// What a button can start outside of mou: shell commands and files, one line each.
    pub fn programs(&self) -> Vec<String> {
        let all = self.rules.iter().flat_map(|r| r.buttons.map.iter().flat_map(|m| m.0.iter()));
        all.flat_map(|m| m.actions().map(move |a| (&m.trigger, a)))
            .filter(|(_, a)| matches!(a, Action::Run(_) | Action::Open(_)))
            .map(|(t, a)| format!("{t}: {a}"))
            .collect()
    }

    /// The rule for every mouse, wherever it is used. Added at the top if there is none.
    pub fn everyday_rule(&mut self) -> usize {
        self.find_everyday().unwrap_or_else(|| {
            let starter = Self::starter().rules;
            self.rules.splice(0..0, starter);
            0
        })
    }

    pub fn find_everyday(&self) -> Option<usize> {
        let when = When::mice();
        self.rules.iter().position(|r| r.enabled && !r.start_over && r.when == when)
    }

    /// The rule with the settings for mice in one app. Added at the end if there is none.
    pub fn app_rule(&mut self, id: &str, name: &str) -> usize {
        let when = When::mice_in(id);
        self.rules.iter().position(|r| r.when == when && !r.is_off_switch()).unwrap_or_else(|| {
            self.rules.push(Rule { name: name.into(), when, ..Default::default() });
            self.rules.len() - 1
        })
    }

    /// Whether [`Self::set_off_in`] has turned mou off for mice in this app.
    pub fn is_off_in(&self, id: &str) -> bool {
        let when = When::mice_in(id);
        self.rules.iter().any(|r| r.enabled && r.when == when && r.is_off_switch())
    }

    /// Turns mou off or on for mice in one app. Settings made for this app stay for later.
    pub fn set_off_in(&mut self, id: &str, name: &str, off: bool) {
        let when = When::mice_in(id);
        self.rules.retain(|r| r.when != when || !r.is_off_switch());
        if off {
            self.rules.push(Rule {
                name: tf!("Off in {}", name),
                start_over: true,
                when,
                ..Default::default()
            });
        }
    }

    pub fn uses_apps(&self) -> bool {
        self.rules.iter().any(|r| r.enabled && !r.when.app.is_empty())
    }

    /// Whether it matters which of these mice an event comes from: a rule for buttons treats them differently, or
    /// slows the pointer of just one.
    pub fn tells_apart<'a>(&self, mice: impl Iterator<Item = &'a DeviceInfo> + Clone) -> bool {
        if mice.clone().nth(1).is_none() {
            return false;
        }
        let slows = |a: &Action| matches!(a, Action::Command(Command::SlowPointer));
        self.rules.iter().any(|r| {
            let of = &r.when.device;
            r.enabled
                && !of.is_empty()
                && (r.buttons != Default::default() || r.pointer.move_to_scroll.is_some())
                && (mice.clone().any(|d| of.matches(d)) != mice.clone().all(|d| of.matches(d))
                    || r.buttons.map.iter().flat_map(|m| &m.0).any(|m| m.actions().any(slows)))
        })
    }

    pub fn uses_displays(&self) -> bool {
        self.rules.iter().any(|r| r.enabled && !r.when.display.is_empty())
    }
}

impl ModifierLayer {
    pub fn get(&self, m: Mods) -> Option<ModifierAction> {
        match m {
            Mods::CMD => self.cmd,
            Mods::SHIFT => self.shift,
            Mods::OPTION => self.option,
            Mods::CTRL => self.ctrl,
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
