//! A device for tests.

use super::*;
use std::collections::VecDeque;

/// A made-up mouse that follows the protocol, including its unpleasant parts.
pub struct Fake {
    /// Feature IDs in the order of their index, starting at 1.
    pub features: Vec<u16>,
    pub replies: VecDeque<Vec<u8>>,
    pub dpi: u16,
    pub wheel_mode: u8,
    pub diverted: Vec<u16>,
    pub busy: u32,
    pub short: bool,
    pub version: u8,
    pub index: u8,
    pub sent: usize,
}

impl Fake {
    pub fn new(features: &[u16]) -> Self {
        Self {
            features: features.to_vec(),
            replies: VecDeque::new(),
            dpi: 1000,
            wheel_mode: 0x04,
            diverted: vec![],
            busy: 0,
            short: true,
            version: 4,
            index: DIRECT,
            sent: 0,
        }
    }

    fn reply(&mut self, p: &Packet, data: &[u8]) {
        let r = Packet { data: data.to_vec(), ..p.clone() };
        self.replies.push_back(r.encode(false));
    }

    pub fn event(&mut self, feature: u16, data: &[u8]) {
        let index = self.features.iter().position(|f| *f == feature).unwrap() as u8 + 1;
        let p = Packet { device: self.index, feature: index, function: 0, software: 0, data: data.to_vec() };
        self.replies.push_back(p.encode(false));
    }

    fn error(&mut self, kind: u8, p: &Packet, code: u8) {
        self.replies.push_back(
            [LONG_REPORT, p.device, kind, p.feature, p.function << 4 | p.software, code]
                .into_iter()
                .chain([0; 14])
                .collect(),
        );
    }
}

impl Transport for Fake {
    fn has_short_report(&self) -> bool {
        self.short
    }

    fn receive(&mut self, _: Ns) -> Result<Option<Vec<u8>>> {
        Ok(self.replies.pop_front())
    }

    fn send(&mut self, report: &[u8]) -> Result<()> {
        self.sent += 1;
        assert!(report.len() == if report[0] == SHORT_REPORT { 7 } else { 20 });
        assert!(self.short || report[0] == LONG_REPORT);
        let p = Packet::parse(report).unwrap();
        if p.device != self.index || self.version < 2 {
            self.error(0x8f, &p, 0x08);
            return Ok(());
        }
        // Noise that must be ignored: another program's answer, and another device.
        self.replies.push_back(Packet { software: 3, ..p.clone() }.encode(false));
        self.replies.push_back(Packet { device: 5, ..p.clone() }.encode(false));
        if self.busy > 0 {
            self.busy -= 1;
            self.error(0xff, &p, BUSY);
            return Ok(());
        }
        let d = &p.data;
        if p.feature == 0 {
            match p.function {
                0 => {
                    let id = u16::from_be_bytes([d[0], d[1]]);
                    let index = self.features.iter().position(|f| *f == id).map_or(0, |i| i as u8 + 1);
                    self.reply(&p, &[index, 0, 0]);
                }
                1 => self.reply(&p, &[self.version, 2, d[2]]),
                _ => self.error(0xff, &p, 7),
            }
            return Ok(());
        }
        match (self.features[usize::from(p.feature) - 1], p.function) {
            (NAME, 0) => self.reply(&p, &[20]),
            (NAME, 1) => {
                let at = usize::from(d[0]);
                self.reply(&p, &b"MX Pretend Mouse 3XY"[at..(at + 16).min(20)]);
            }
            (UNIFIED_BATTERY, 1) => self.reply(&p, &[73, 4, 1, 1]),
            (BATTERY_LEVEL, 0) => self.reply(&p, &[50, 20, 0]),
            (BATTERY_VOLTAGE, 0) => self.reply(&p, &[0x0f, 0x0a, 0x80]),
            (DPI, 1) => self.reply(&p, &[0, 0x00, 0xc8, 0xe0, 0x32, 0x1f, 0x40, 0, 0]),
            (DPI, 2) => {
                let [a, b] = self.dpi.to_be_bytes();
                self.reply(&p, &[0, a, b, 0x03, 0xe8]);
            }
            (DPI, 3) => {
                self.dpi = u16::from_be_bytes([d[1], d[2]]);
                self.reply(&p, &d.clone());
            }
            (HIRES_WHEEL, 0) => self.reply(&p, &[8, 0]),
            (HIRES_WHEEL, 1) => self.reply(&p, &[self.wheel_mode]),
            (HIRES_WHEEL, 2) => {
                self.wheel_mode = d[0];
                self.reply(&p, &[d[0]]);
            }
            (CONTROLS, 0) => self.reply(&p, &[2]),
            (CONTROLS, 1) => {
                let c = [[0x00, 0x50, 0, 0x38, 0x01], [0x00, 0xc3, 0, 0x9c, 0x20]][usize::from(d[0])];
                self.reply(&p, &c);
            }
            (CONTROLS, 3) => {
                let id = u16::from_be_bytes([d[0], d[1]]);
                self.diverted.retain(|c| *c != id);
                if d[2] & 1 != 0 {
                    self.diverted.push(id);
                }
                assert_eq!(d[2] & 0xfe, 0x02, "only the divert bit may change");
                self.reply(&p, &d.clone());
            }
            _ => self.error(0xff, &p, 7),
        }
        Ok(())
    }
}
