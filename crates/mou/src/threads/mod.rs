//! The threads behind the interface. They talk to the main thread only through [`News`].

pub mod actions;
pub mod capture;
pub mod drivers;
pub mod events;
pub mod hover;
pub mod latency;
pub mod mouse;

use mou_core::engine::Trace;
use mou_core::trigger::Trigger;
use mou_core::types::{DeviceId, Point};
use mou_core::wheel::WheelKind;
use std::sync::Arc;

/// What the main thread gets to know.
#[derive(Debug)]
pub enum News {
    /// Events cannot be changed: the permission is missing or was taken away.
    NoTaps,
    /// The event code failed too often and was switched off.
    Broken,
    AutoScrollMark(Option<Point>),
    /// The pointer is on another display. Only told if rules depend on it.
    Display(Option<Arc<str>>),
    WheelDetected(DeviceId, WheelKind),
    Traces(Vec<Trace>),
    Captured(Trigger),
    NextProfile,
    SetProfile(Arc<str>),
    Pause,
    /// A mapping slows the pointer of a device, or no longer does. `None` means every mouse.
    SlowPointer(Option<DeviceId>, bool),
    /// Something did not work, in words for the user.
    Problem(String),
    Hardware(Vec<drivers::Hardware>),
    /// How long events wait, for the inspector.
    Latency(latency::Summary),
}

pub type Tell = Arc<dyn Fn(News) + Send + Sync>;
