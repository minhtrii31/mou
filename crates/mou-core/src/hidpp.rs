//! The HID++ protocol of Logitech mice, versions 2.0 and later. Only builds and reads packets; the caller
//! provides the connection. The numbers come from Logitech's published feature descriptions.
//!
//! mou uses a feature only after the device itself has listed it, and never tries unknown commands.

use crate::text::t;
use crate::tf;
use crate::types::{MS, Ns};
use std::fmt;
use std::ops::RangeInclusive;

pub const VENDOR: u32 = 0x046d;
pub const SHORT_REPORT: u8 = 0x10;
pub const LONG_REPORT: u8 = 0x11;
const SHORT_LEN: usize = 7;
const LONG_LEN: usize = 20;
/// The device itself, when it is connected directly.
pub const DIRECT: u8 = 0xff;
/// Marks answers to mou, as opposed to other programs that talk to the same device.
const SOFTWARE: u8 = 0x0d;
const TIMEOUT: Ns = 600 * MS;
const RETRIES: u32 = 3;
const BUSY: u8 = 0x08;

const NAME: u16 = 0x0005;
const BATTERY_LEVEL: u16 = 0x1000;
const BATTERY_VOLTAGE: u16 = 0x1001;
const UNIFIED_BATTERY: u16 = 0x1004;
const CONTROLS: u16 = 0x1b04;
const HIRES_WHEEL: u16 = 0x2121;
const DPI: u16 = 0x2201;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The connection is gone.
    Closed(String),
    /// No answer in time.
    Timeout,
    /// Nothing is connected at this index, or it does not speak HID++ 2.0.
    NoDevice,
    /// The device refused.
    Refused(u8),
    /// The device does not have this feature.
    Unsupported,
    /// The answer makes no sense.
    Malformed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed(why) => f.write_str(&tf!("the connection to the device failed: {}", why)),
            Self::Timeout => f.write_str(t("the device did not answer")),
            Self::NoDevice => f.write_str(t("no device that supports HID++ 2.0")),
            Self::Refused(code) => f.write_str(&tf!("the device refused the request (code {})", code)),
            Self::Unsupported => f.write_str(t("the device does not support this")),
            Self::Malformed => f.write_str(t("the device sent an answer that makes no sense")),
        }
    }
}

type Result<T> = std::result::Result<T, Error>;

/// A connection that carries whole HID reports, including the report ID.
pub trait Transport {
    fn send(&mut self, report: &[u8]) -> Result<()>;
    /// Waits for the next report. `None` after the timeout.
    fn receive(&mut self, timeout: Ns) -> Result<Option<Vec<u8>>>;
    /// Whether the device declares the short report; Bluetooth devices often have only the long one.
    fn has_short_report(&self) -> bool;
}

/// A decoded report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    pub device: u8,
    pub feature: u8,
    pub function: u8,
    pub software: u8,
    pub data: Vec<u8>,
}

impl Packet {
    pub fn parse(report: &[u8]) -> Option<Self> {
        let len = match *report.first()? {
            SHORT_REPORT => SHORT_LEN,
            LONG_REPORT => LONG_LEN,
            _ => return None,
        };
        // Some systems pad reports, but a short one is broken.
        let r = report.get(..len)?;
        Some(Self {
            device: r[1],
            feature: r[2],
            function: r[3] >> 4,
            software: r[3] & 0x0f,
            data: r[4..].to_vec(),
        })
    }

    pub fn encode(&self, short_allowed: bool) -> Vec<u8> {
        let short = short_allowed && self.data.len() <= SHORT_LEN - 4;
        let (id, len) = if short { (SHORT_REPORT, SHORT_LEN) } else { (LONG_REPORT, LONG_LEN) };
        let mut r = vec![id, self.device, self.feature, self.function << 4 | self.software];
        r.extend(self.data.iter().take(LONG_LEN - 4));
        r.resize(len, 0);
        r
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charging {
    Discharging,
    Charging,
    Full,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    /// In percent. Some mice only know "low" or "good"; then this is a rough value.
    pub percent: u8,
    pub charging: Charging,
}

/// DPI values a sensor accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DpiValues {
    List(Vec<u16>),
    Steps { range: RangeInclusive<u16>, step: u16 },
}

impl DpiValues {
    fn parse(data: &[u8]) -> Option<Self> {
        let mut list = Vec::new();
        let mut step = None;
        for pair in data.as_chunks::<2>().0 {
            let v = u16::from_be_bytes(*pair);
            if v == 0 {
                break;
            }
            if v >> 13 == 0b111 {
                step = Some(v & 0x1fff);
            } else {
                list.push(v);
            }
        }
        match (step, list.as_slice()) {
            (Some(step), &[lo, hi]) if step > 0 && lo < hi => Some(Self::Steps { range: lo..=hi, step }),
            (None, [_, ..]) => {
                list.sort_unstable();
                Some(Self::List(list))
            }
            _ => None,
        }
    }

    /// The closest value the sensor accepts.
    pub fn nearest(&self, wanted: u32) -> u16 {
        match self {
            Self::List(l) => {
                l.iter().copied().min_by_key(|v| u32::from(*v).abs_diff(wanted)).unwrap_or_default()
            }
            Self::Steps { range, step } => {
                let (lo, hi, step) = (u32::from(*range.start()), u32::from(*range.end()), u32::from(*step));
                let v = wanted.clamp(lo, hi);
                (lo + (v - lo + step / 2) / step * step).min(hi) as u16
            }
        }
    }

    pub fn bounds(&self) -> (u16, u16) {
        match self {
            Self::List(l) => (l.first().copied().unwrap_or(0), l.last().copied().unwrap_or(0)),
            Self::Steps { range, .. } => (*range.start(), *range.end()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dpi {
    pub values: DpiValues,
    pub current: u16,
    pub default: u16,
}

/// A wheel that can report fractions of a notch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HiresWheel {
    /// Steps per notch in high-resolution mode.
    pub multiplier: u8,
    pub on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control {
    pub id: u16,
    /// Whether its presses can be sent to software.
    pub divertable: bool,
    /// Whether macOS sees it as a normal mouse button.
    pub is_mouse_button: bool,
}

/// Names for controls whose meaning is documented.
pub fn control_name(id: u16) -> Option<&'static str> {
    Some(match id {
        0x0050 => "Left button",
        0x0051 => "Right button",
        0x0052 => "Middle button",
        0x0053 => "Back button",
        0x0056 => "Forward button",
        0x005b => "Wheel tilt left",
        0x005d => "Wheel tilt right",
        0x00c3 => "Gesture button",
        0x00c4 => "Wheel mode button",
        0x00d7 => "Virtual gesture button",
        0x00ed => "DPI button",
        0x00fd => "DPI switch",
        _ => return None,
    })
}

/// What a device can do, as far as it says so itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub name: Option<String>,
    pub battery: bool,
    pub dpi: Option<Dpi>,
    pub wheel: Option<HiresWheel>,
    pub controls: Vec<Control>,
}

/// Something the device reported by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    ControlDown(u16),
    ControlUp(u16),
    Battery(Battery),
    /// The device was switched on or reconnected, and may have forgotten its settings.
    Connected,
}

/// A conversation with one device.
pub struct Session<T> {
    transport: T,
    device: u8,
    features: Vec<(u16, u8)>,
    battery: Option<u16>,
    /// Diverted controls that are down.
    down: Vec<u16>,
    /// Reports that arrived while mou waited for an answer.
    waiting: Vec<Packet>,
}

impl<T: Transport> Session<T> {
    /// Connects to the device at `index`: [`DIRECT`], or 1 to 6 behind a receiver.
    pub fn open(transport: T, index: u8) -> std::result::Result<Self, (T, Error)> {
        let mut s =
            Self { transport, device: index, features: vec![], battery: None, down: vec![], waiting: vec![] };
        match s.ping() {
            Ok(major) if major >= 2 => Ok(s),
            Ok(_) => Err((s.transport, Error::NoDevice)),
            Err(e) => Err((s.transport, e)),
        }
    }

    pub fn into_transport(self) -> T {
        self.transport
    }

    pub fn index(&self) -> u8 {
        self.device
    }

    /// Asks for the protocol version. This request is safe for every HID++ device.
    pub fn ping(&mut self) -> Result<u8> {
        const MARK: u8 = 0x5a;
        let r = self.request(0, 1, &[0, 0, MARK])?;
        match r.as_slice() {
            [major, _, MARK, ..] => Ok(*major),
            _ => Err(Error::Malformed),
        }
    }

    fn request(&mut self, feature: u8, function: u8, params: &[u8]) -> Result<Vec<u8>> {
        for _ in 0..RETRIES {
            match self.request_once(feature, function, params) {
                Err(Error::Refused(BUSY)) => {}
                other => return other,
            }
        }
        Err(Error::Refused(BUSY))
    }

    fn request_once(&mut self, feature: u8, function: u8, params: &[u8]) -> Result<Vec<u8>> {
        let p = Packet { device: self.device, feature, function, software: SOFTWARE, data: params.to_vec() };
        let report = p.encode(self.transport.has_short_report());
        self.transport.send(&report)?;
        // Other reports may come first, but not without end.
        for _ in 0..64 {
            let Some(report) = self.transport.receive(TIMEOUT)? else { return Err(Error::Timeout) };
            let Some(r) = Packet::parse(&report) else { continue };
            if r.device != self.device {
                continue;
            }
            let address = function << 4 | SOFTWARE;
            // Errors repeat the feature and address of the request in the next two bytes.
            let of_request = r.function << 4 | r.software == feature && r.data[0] == address;
            match r.feature {
                0xff if of_request => return Err(Error::Refused(r.data[1])),
                // Version 1 of the protocol: a receiver, an old mouse, or an empty slot.
                0x8f if of_request => return Err(Error::NoDevice),
                f if f == feature && r.function == function && r.software == SOFTWARE => return Ok(r.data),
                _ if r.software == 0 && self.waiting.len() < 64 => self.waiting.push(r),
                _ => {}
            }
        }
        Err(Error::Timeout)
    }

    /// The device's own index for a feature.
    fn feature(&mut self, id: u16) -> Result<u8> {
        if let Some(&(_, index)) = self.features.iter().find(|(f, _)| *f == id) {
            return if index == 0 { Err(Error::Unsupported) } else { Ok(index) };
        }
        let [hi, lo] = id.to_be_bytes();
        let index = *self.request(0, 0, &[hi, lo])?.first().ok_or(Error::Malformed)?;
        self.features.push((id, index));
        if index == 0 { Err(Error::Unsupported) } else { Ok(index) }
    }

    fn call(&mut self, feature: u16, function: u8, params: &[u8]) -> Result<Vec<u8>> {
        let index = self.feature(feature)?;
        self.request(index, function, params)
    }

    pub fn capabilities(&mut self) -> Result<Capabilities> {
        /// A missing feature is an answer, a broken connection is not.
        fn optional<V>(r: Result<V>) -> Result<Option<V>> {
            match r {
                Ok(v) => Ok(Some(v)),
                Err(e @ (Error::Closed(_) | Error::Timeout)) => Err(e),
                Err(_) => Ok(None),
            }
        }
        Ok(Capabilities {
            name: optional(self.name())?,
            battery: optional(self.battery())?.is_some(),
            dpi: optional(self.dpi())?,
            wheel: optional(self.wheel())?,
            controls: optional(self.controls())?.unwrap_or_default(),
        })
    }

    fn name(&mut self) -> Result<String> {
        let len = usize::from(self.call(NAME, 0, &[])?[0]).min(64);
        let mut name = Vec::new();
        while name.len() < len {
            let part = self.call(NAME, 1, &[name.len() as u8])?;
            name.extend(part.iter().take(len - name.len()));
        }
        name.retain(|b| *b != 0);
        String::from_utf8(name).map_err(|_| Error::Malformed)
    }

    pub fn battery(&mut self) -> Result<Battery> {
        for id in [UNIFIED_BATTERY, BATTERY_LEVEL, BATTERY_VOLTAGE] {
            if self.battery.is_some_and(|b| b != id) {
                continue;
            }
            let function = if id == UNIFIED_BATTERY { 1 } else { 0 };
            match self.call(id, function, &[]) {
                Ok(d) => {
                    self.battery = Some(id);
                    return battery(id, &d).ok_or(Error::Malformed);
                }
                Err(Error::Unsupported) => {}
                Err(e) => return Err(e),
            }
        }
        Err(Error::Unsupported)
    }

    pub fn dpi(&mut self) -> Result<Dpi> {
        let list = self.call(DPI, 1, &[0])?;
        let values = DpiValues::parse(&list[1..]).ok_or(Error::Malformed)?;
        let d = self.call(DPI, 2, &[0])?;
        let [_, a, b, c, e, ..] = d[..] else { return Err(Error::Malformed) };
        let default = u16::from_be_bytes([c, e]);
        let current = match u16::from_be_bytes([a, b]) {
            0 => default,
            v => v,
        };
        Ok(Dpi { values, current, default })
    }

    /// Sets the DPI and returns what the device really uses now.
    pub fn set_dpi(&mut self, dpi: u16) -> Result<u16> {
        let [hi, lo] = dpi.to_be_bytes();
        self.call(DPI, 3, &[0, hi, lo])?;
        Ok(self.dpi()?.current)
    }

    pub fn wheel(&mut self) -> Result<HiresWheel> {
        let multiplier = self.call(HIRES_WHEEL, 0, &[])?[0];
        let mode = self.call(HIRES_WHEEL, 1, &[])?[0];
        if multiplier == 0 {
            return Err(Error::Malformed);
        }
        Ok(HiresWheel { multiplier, on: mode & 0x02 != 0 })
    }

    /// Changes only the resolution and keeps the other bits of the mode.
    pub fn set_hires(&mut self, on: bool) -> Result<()> {
        let mode = self.call(HIRES_WHEEL, 1, &[])?[0];
        let new = if on { mode | 0x02 } else { mode & !0x02 };
        if new != mode {
            self.call(HIRES_WHEEL, 2, &[new])?;
        }
        Ok(())
    }

    pub fn controls(&mut self) -> Result<Vec<Control>> {
        let count = self.call(CONTROLS, 0, &[])?[0].min(64);
        (0..count)
            .map(|i| {
                let d = self.call(CONTROLS, 1, &[i])?;
                Ok(Control {
                    id: u16::from_be_bytes([d[0], d[1]]),
                    is_mouse_button: d[4] & 0x01 != 0,
                    divertable: d[4] & 0x20 != 0,
                })
            })
            .collect()
    }

    /// Sends the presses of a control to mou, or back to the system. The device forgets this by itself
    /// when it is switched off.
    pub fn divert(&mut self, control: u16, on: bool) -> Result<()> {
        let [hi, lo] = control.to_be_bytes();
        // Bit 0 is the new value, bit 1 says that it should change.
        self.call(CONTROLS, 3, &[hi, lo, if on { 0x03 } else { 0x02 }]).map(drop)
    }

    /// Waits for something the device reports by itself.
    pub fn poll(&mut self, timeout: Ns) -> Result<Vec<Report>> {
        if self.waiting.is_empty()
            && let Some(p) = self.transport.receive(timeout)?.and_then(|r| Packet::parse(&r))
        {
            self.waiting.push(p);
        }
        let mut out = Vec::new();
        for p in std::mem::take(&mut self.waiting) {
            self.report(&p, &mut out);
        }
        Ok(out)
    }

    fn report(&mut self, p: &Packet, out: &mut Vec<Report>) {
        // "Device connected", sent by receivers in the old format.
        if p.device == self.device && p.feature == 0x41 {
            out.extend(self.release_controls());
            // Bit 6 of the first byte: the link is down.
            if p.data[0] & 0x40 == 0 {
                out.push(Report::Connected);
            }
            return;
        }
        if p.device != self.device || p.software != 0 || p.function != 0 || p.feature == 0 {
            return;
        }
        let Some(&(id, _)) = self.features.iter().find(|(_, index)| *index == p.feature) else { return };
        match id {
            CONTROLS => {
                let now: Vec<u16> = p
                    .data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .take(4)
                    .map(|c| u16::from_be_bytes(*c))
                    .filter(|c| *c != 0)
                    .collect();
                out.extend(self.down.iter().filter(|c| !now.contains(c)).map(|c| Report::ControlUp(*c)));
                out.extend(now.iter().filter(|c| !self.down.contains(c)).map(|c| Report::ControlDown(*c)));
                self.down = now;
            }
            UNIFIED_BATTERY | BATTERY_LEVEL | BATTERY_VOLTAGE => {
                out.extend(battery(id, &p.data).map(Report::Battery))
            }
            _ => {}
        }
    }

    /// Reports every control that is still down as released.
    pub fn release_controls(&mut self) -> Vec<Report> {
        self.down.drain(..).map(Report::ControlUp).collect()
    }
}

fn battery(feature: u16, d: &[u8]) -> Option<Battery> {
    let &[a, b, c, ..] = d else { return None };
    Some(match feature {
        UNIFIED_BATTERY => {
            // `b` has one bit per level: critical, low, good, full. Some mice give only that.
            let percent = match (a, b) {
                (1..=100, _) => a,
                (_, b) if b & 8 != 0 => 100,
                (_, b) if b & 4 != 0 => 55,
                (_, b) if b & 2 != 0 => 20,
                _ => 5,
            };
            let charging = match c {
                0 => Charging::Discharging,
                1 | 2 => Charging::Charging,
                3 => Charging::Full,
                _ => Charging::Error,
            };
            Battery { percent, charging }
        }
        BATTERY_LEVEL => {
            let charging = match c {
                0 => Charging::Discharging,
                1 | 2 | 4 => Charging::Charging,
                3 => Charging::Full,
                _ => Charging::Error,
            };
            // While charging, some mice report 0.
            Battery { percent: if a == 0 && charging == Charging::Full { 100 } else { a.min(100) }, charging }
        }
        BATTERY_VOLTAGE => {
            let mv = u16::from_be_bytes([a, b]);
            let charging = if c & 0x80 == 0 {
                Charging::Discharging
            } else if c & 0x07 == 1 {
                Charging::Full
            } else {
                Charging::Charging
            };
            Battery { percent: percent_from_voltage(mv), charging }
        }
        _ => return None,
    })
}

/// The usual discharge curve of a lithium cell.
fn percent_from_voltage(mv: u16) -> u8 {
    const POINTS: [(u16, u8); 8] =
        [(3500, 0), (3650, 5), (3720, 20), (3780, 40), (3850, 55), (3950, 75), (4060, 90), (4180, 100)];
    let after = POINTS.iter().position(|(v, _)| mv < *v);
    match after {
        Some(0) => 0,
        None => 100,
        Some(i) => {
            let ((v0, p0), (v1, p1)) = (POINTS[i - 1], POINTS[i]);
            let part = f64::from(mv - v0) / f64::from(v1 - v0);
            (f64::from(p0) + part * f64::from(p1 - p0)).round() as u8
        }
    }
}

#[cfg(any(test, feature = "fake-device"))]
pub mod fake;
#[cfg(test)]
mod tests;
