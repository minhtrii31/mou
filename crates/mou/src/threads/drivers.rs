//! Hardware features of a mouse. Every kind of hardware gets a [`Driver`]; the interface only sees what a
//! driver found out by asking the device.

use super::events::{self, Events};
use super::{News, Tell};
use mou_core::hidpp::{
    Battery, Capabilities, DIRECT, DpiValues, Error, Report, Session, Transport, control_name,
};
use mou_core::text::t;
use mou_core::tf;
use mou_core::types::{Button, DeviceId, DeviceInfo, MS, Ns, SEC};
use mou_store::journal::{Identity, Journal};
use mou_store::{log, undo};
use mou_sys::rawhid::{Connection, Interface, interfaces};
use mou_sys::runloop::{self, Source, Waker};
use mou_sys::{guard, time};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};

/// What a device can do and what it is set to.
#[derive(Clone, Debug, PartialEq)]
pub struct Hardware {
    pub driver: &'static str,
    /// The pointing devices whose events come from this hardware.
    pub devices: Vec<DeviceId>,
    pub name: Option<String>,
    pub battery: Option<Battery>,
    pub dpi: Option<(DpiValues, u16)>,
    /// Whether the high-resolution mode is on, if there is one.
    pub high_resolution: Option<bool>,
    /// Buttons that only the driver can see.
    pub buttons: Vec<(Button, String)>,
    pub problem: Option<String>,
}

/// What the rules want from a device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub dpi: Option<u32>,
    pub high_resolution: Option<bool>,
    /// Special buttons that have a mapping. Others keep their normal function.
    pub controls: BTreeSet<u16>,
}

pub enum Signal {
    Control(u16, bool),
    /// Steps per notch, now that the mode has changed.
    Multiplier(f64),
}

/// One kind of hardware.
pub trait Driver {
    /// What is known without asking the device again.
    fn hardware(&self) -> Hardware;
    /// Changes what differs. The original goes into the journal first.
    fn apply(&mut self, wanted: &Wanted, journal: &mut Journal) -> Result<Vec<Signal>, Error>;
    /// Handles what the device has sent by itself. Does not wait.
    fn poll(&mut self) -> Result<Vec<Signal>, Error>;
    fn refresh_battery(&mut self) -> Result<(), Error>;
    /// Puts everything back that this driver has changed.
    fn restore(&mut self, journal: &mut Journal) -> Vec<Signal>;
    /// The device asked to be set up again, because it was switched on.
    fn needs_setup(&mut self) -> bool;
}

/// Logitech mice, directly connected or behind a receiver.
pub struct HidPlusPlus<T> {
    session: Session<T>,
    identity: Identity,
    devices: Vec<DeviceId>,
    can: Capabilities,
    battery: Option<Battery>,
    diverted: BTreeSet<u16>,
    restarted: bool,
}

const HIRES: &str = "high-resolution-wheel";

fn control_setting(c: u16) -> String {
    Button::special(c).to_string()
}

impl<T: Transport> HidPlusPlus<T> {
    pub fn new(mut session: Session<T>, identity: Identity, devices: Vec<DeviceId>) -> Result<Self, Error> {
        let can = session.capabilities()?;
        let battery = if can.battery { session.battery().ok() } else { None };
        Ok(Self { session, identity, devices, can, battery, diverted: BTreeSet::new(), restarted: false })
    }

    /// Whether this is something with a wheel or sensor, and not a keyboard at the same receiver.
    fn is_mouse(&self) -> bool {
        self.can.dpi.is_some()
            || self.can.wheel.is_some()
            || self.can.controls.iter().any(|c| c.is_mouse_button)
    }

    fn change(&mut self, journal: &mut Journal, setting: &str, current: u32, new: u32) -> Result<(), Error> {
        journal
            .before_hardware_change(&self.identity, self.session.index(), setting, current, new)
            .map_err(|e| Error::Closed(tf!("the original value cannot be saved: {}", e)))?;
        undo::write_hardware(&mut self.session, setting, new)
    }

    fn original(&self, journal: &Journal, setting: &str) -> Option<u32> {
        let mut entries = journal.content().hardware.iter();
        entries
            .find(|e| {
                e.device.is_same_device(&self.identity)
                    && e.slot == self.session.index()
                    && e.setting == setting
            })
            .map(|e| e.original)
    }

    /// Goes back to the original value and drops the record of it.
    fn undo(&mut self, journal: &mut Journal, setting: &str) -> Result<Option<u32>, Error> {
        let Some(value) = self.original(journal, setting) else { return Ok(None) };
        undo::write_hardware(&mut self.session, setting, value)?;
        let entry = journal.content().hardware.iter().find(|e| {
            e.device.is_same_device(&self.identity) && e.slot == self.session.index() && e.setting == setting
        });
        if let Some(e) = entry.cloned() {
            let _ = journal.forget_hardware(&e);
        }
        Ok(Some(value))
    }

    fn multiplier(&self) -> f64 {
        self.can.wheel.filter(|w| w.on).map_or(1.0, |w| f64::from(w.multiplier.max(1)))
    }
}

impl<T: Transport> Driver for HidPlusPlus<T> {
    fn hardware(&self) -> Hardware {
        let name = |c: u16| {
            control_name(c).map_or_else(|| tf!("Control 0x{}", format!("{:04x}", c)), |n| t(n).to_string())
        };
        let special = self.can.controls.iter().filter(|c| c.divertable && !c.is_mouse_button);
        Hardware {
            driver: "Logitech HID++",
            devices: self.devices.clone(),
            name: self.can.name.clone(),
            battery: self.battery,
            dpi: self.can.dpi.as_ref().map(|d| (d.values.clone(), d.current)),
            high_resolution: self.can.wheel.map(|w| w.on),
            buttons: special.map(|c| (Button::special(c.id), name(c.id))).collect(),
            problem: None,
        }
    }

    fn apply(&mut self, wanted: &Wanted, journal: &mut Journal) -> Result<Vec<Signal>, Error> {
        let mut out = Vec::new();
        if let Some(dpi) = self.can.dpi.clone() {
            match wanted.dpi.map(|w| dpi.values.nearest(w)) {
                Some(v) if v != dpi.current => {
                    self.change(journal, "dpi", dpi.current.into(), v.into())?;
                    self.can.dpi = Some(mou_core::hidpp::Dpi { current: v, ..dpi });
                }
                None => {
                    if let Some(v) = self.undo(journal, "dpi")? {
                        self.can.dpi = Some(mou_core::hidpp::Dpi { current: v as u16, ..dpi });
                    }
                }
                Some(_) => {}
            }
        }
        if let Some(mut wheel) = self.can.wheel {
            let new = match wanted.high_resolution {
                Some(on) if on != wheel.on => {
                    self.change(journal, HIRES, wheel.on.into(), on.into())?;
                    Some(on)
                }
                None => self.undo(journal, HIRES)?.map(|v| v != 0),
                Some(_) => None,
            };
            if let Some(on) = new {
                wheel.on = on;
                self.can.wheel = Some(wheel);
            }
            out.push(Signal::Multiplier(self.multiplier()));
        }
        for c in self.can.controls.clone().iter().filter(|c| c.divertable) {
            let want = wanted.controls.contains(&c.id);
            if want && !self.diverted.contains(&c.id) {
                self.change(journal, &control_setting(c.id), 0, 1)?;
                self.diverted.insert(c.id);
            } else if !want && self.original(journal, &control_setting(c.id)).is_some() {
                self.undo(journal, &control_setting(c.id))?;
                self.diverted.remove(&c.id);
            }
        }
        Ok(out)
    }

    fn poll(&mut self) -> Result<Vec<Signal>, Error> {
        let mut out = Vec::new();
        for r in self.session.poll(0)? {
            match r {
                Report::ControlDown(c) => out.push(Signal::Control(c, true)),
                Report::ControlUp(c) => out.push(Signal::Control(c, false)),
                Report::Battery(b) => self.battery = Some(b),
                Report::Connected => {
                    // It may have forgotten everything, also that a button was down.
                    out.extend(release(&mut self.session));
                    self.diverted.clear();
                    self.restarted = true;
                }
            }
        }
        Ok(out)
    }

    fn refresh_battery(&mut self) -> Result<(), Error> {
        if self.can.battery {
            self.battery = Some(self.session.battery()?);
        }
        Ok(())
    }

    fn restore(&mut self, journal: &mut Journal) -> Vec<Signal> {
        let mut out = release(&mut self.session);
        out.extend(self.apply(&Wanted::default(), journal).unwrap_or_default());
        out
    }

    fn needs_setup(&mut self) -> bool {
        if !std::mem::take(&mut self.restarted) {
            return false;
        }
        match self.session.capabilities() {
            Ok(c) => {
                self.can = c;
                true
            }
            Err(_) => {
                // Not ready yet; the next round tries again.
                self.restarted = true;
                false
            }
        }
    }
}

fn release<T: Transport>(s: &mut Session<T>) -> Vec<Signal> {
    s.release_controls()
        .into_iter()
        .filter_map(|r| match r {
            Report::ControlUp(c) => Some(Signal::Control(c, false)),
            _ => None,
        })
        .collect()
}

/// Looks for a mouse behind an interface: directly, or at one of the places of a receiver.
pub fn find_mice<T: Transport>(
    mut transport: T,
    identity: &Identity,
    devices: &[DeviceId],
) -> Result<HidPlusPlus<T>, Error> {
    let mut why = Error::NoDevice;
    for index in std::iter::once(DIRECT).chain(1..=6) {
        match Session::open(transport, index) {
            Ok(s) => {
                let d = HidPlusPlus::new(s, identity.clone(), devices.to_vec())?;
                if d.is_mouse() {
                    return Ok(d);
                }
                transport = d.session.into_transport();
            }
            Err((_, e @ Error::Closed(_))) => return Err(e),
            Err((t, e)) => {
                transport = t;
                why = e;
            }
        }
    }
    Err(why)
}

// ---- the thread ----

pub enum Message {
    /// All connected mice, with what the rules want from each.
    Devices(Vec<(DeviceId, DeviceInfo, Wanted)>),
    /// Restore everything and let go of the devices. The answer names what could not be restored; without anyone waiting
    /// for it, that becomes news.
    Release(Option<Sender<Vec<String>>>),
    Stop,
}

#[derive(Clone)]
pub struct Drivers {
    queue: Sender<Message>,
    waker: Waker,
}

impl Drivers {
    pub fn send(&self, m: Message) {
        if self.queue.send(m).is_ok() {
            self.waker.wake();
        }
    }

    /// Restores all devices and waits for that. A device can take seconds to answer, so only when mou ends.
    pub fn release(&self) -> Vec<String> {
        let (tx, rx) = channel();
        self.send(Message::Release(Some(tx)));
        rx.recv_timeout(std::time::Duration::from_secs(5))
            .unwrap_or_else(|_| vec![t("the device did not answer").into()])
    }
}

pub fn start(journal: PathBuf, tell: Tell, events: Events) -> Drivers {
    let (ready_tx, ready_rx) = channel();
    std::thread::Builder::new()
        .name("mou.drivers".into())
        .spawn(move || {
            let (tx, rx) = channel();
            let woken = Rc::new(RefCell::new(()));
            let source = Source::new(move || drop(woken.try_borrow_mut()));
            let _ = ready_tx.send(Drivers { queue: tx, waker: source.waker() });
            let mut m = Manager {
                journal,
                tell,
                events,
                wanted: vec![],
                open: vec![],
                shown: vec![],
                next_try: 0,
                next_battery: 0,
            };
            loop {
                while let Ok(message) = rx.try_recv() {
                    if matches!(message, Message::Stop) {
                        return;
                    }
                    guard::guard((), || m.message(message));
                }
                guard::guard((), || m.work());
                // Reports of the devices end the waiting early.
                runloop::run_for(m.pause());
            }
        })
        .expect("the driver thread can start");
    ready_rx.recv().expect("the driver thread is running")
}

struct Manager {
    journal: PathBuf,
    tell: Tell,
    events: Events,
    wanted: Vec<(DeviceId, DeviceInfo, Wanted)>,
    open: Vec<(Interface, HidPlusPlus<Connection>)>,
    shown: Vec<Hardware>,
    /// When to look again for a mouse that did not answer.
    next_try: Ns,
    next_battery: Ns,
}

const RETRY: Ns = 30 * SEC;
const BATTERY_INTERVAL: Ns = 600 * SEC;

impl Manager {
    fn message(&mut self, m: Message) {
        match m {
            Message::Devices(d) => {
                let same = d.iter().map(|x| x.0).eq(self.wanted.iter().map(|x| x.0));
                self.wanted = d;
                if !same {
                    self.connect();
                }
                self.apply();
            }
            Message::Release(tx) => {
                self.wanted.clear();
                let mut journal = Journal::open(&self.journal).0;
                for (_, mut d) in std::mem::take(&mut self.open) {
                    let s = d.restore(&mut journal);
                    self.forward(&d.devices, s);
                }
                // Devices that this run never opened may still be in the journal.
                let left = undo::restore_hardware(&mut journal).remaining;
                match tx {
                    Some(tx) => drop(tx.send(left)),
                    None => left.into_iter().for_each(|l| (self.tell)(News::Problem(l))),
                }
                self.show();
            }
            Message::Stop => {}
        }
    }

    fn logitech(&self) -> impl Iterator<Item = &(DeviceId, DeviceInfo, Wanted)> {
        self.wanted.iter().filter(|w| w.1.vendor == mou_core::hidpp::VENDOR)
    }

    fn connect(&mut self) {
        self.next_try = 0;
        let found = if self.logitech().next().is_some() { interfaces() } else { vec![] };
        self.open.retain(|(i, _)| found.contains(i));
        for i in found {
            if self.open.iter().any(|(o, _)| *o == i) {
                continue;
            }
            // The interface for HID++ and the one that moves the pointer are parts of one device.
            let mice: Vec<_> = self
                .logitech()
                .filter(|(_, d, _)| {
                    d.product == i.product && (d.location == i.location || i.location.is_none())
                })
                .collect();
            let Some((_, first, _)) = mice.first() else { continue };
            let ids: Vec<DeviceId> = mice.iter().map(|m| m.0).collect();
            let identity = Identity::from(first);
            match Connection::open(&i).and_then(|c| find_mice(c, &identity, &ids)) {
                Ok(d) => {
                    log::line("driver: Logitech HID++ device opened");
                    self.open.push((i, d));
                }
                Err(e) => {
                    log::line(&format!("driver: no answer from a Logitech device: {e}"));
                    self.next_try = time::now() + RETRY;
                }
            }
        }
    }

    fn apply(&mut self) {
        let mut journal = Journal::open(&self.journal).0;
        let mut signals = vec![];
        for (_, d) in &mut self.open {
            let Some(w) = self.wanted.iter().find(|w| d.devices.contains(&w.0)) else { continue };
            match d.apply(&w.2, &mut journal) {
                Ok(s) => signals.push((d.devices.clone(), s)),
                Err(e) => (self.tell)(News::Problem(format!("{}: {e}", w.1.name))),
            }
        }
        for (ids, s) in signals {
            self.forward(&ids, s);
        }
        self.show();
    }

    fn work(&mut self) {
        let mut signals = vec![];
        let mut lost = false;
        let mut setup = false;
        self.open.retain_mut(|(_, d)| match d.poll() {
            Ok(s) => {
                signals.push((d.devices.clone(), s));
                setup |= d.needs_setup();
                true
            }
            Err(_) => {
                // Nobody will report the release any more.
                signals.push((d.devices.clone(), release(&mut d.session)));
                lost = true;
                false
            }
        });
        for (ids, s) in signals {
            self.forward(&ids, s);
        }
        let now = time::now();
        if lost {
            self.next_try = now + RETRY;
        }
        if setup {
            self.apply();
        }
        if self.next_try != 0 && now >= self.next_try {
            self.connect();
            self.apply();
        }
        if !self.open.is_empty() && now >= self.next_battery {
            self.next_battery = now + BATTERY_INTERVAL;
            for (_, d) in &mut self.open {
                let _ = d.refresh_battery();
            }
        }
        self.show();
    }

    fn pause(&self) -> Ns {
        if self.open.iter().any(|(_, d)| d.restarted) {
            return 500 * MS;
        }
        let now = time::now();
        let mut next = now + 3600 * SEC;
        if self.next_try != 0 {
            next = next.min(self.next_try);
        }
        if !self.open.is_empty() {
            next = next.min(self.next_battery);
        }
        next.saturating_sub(now).max(MS)
    }

    fn forward(&self, devices: &[DeviceId], signals: Vec<Signal>) {
        for s in signals {
            for d in devices {
                match s {
                    // One press must not count once per interface.
                    Signal::Control(c, down) => {
                        if devices.first() == Some(d) {
                            self.events.send(events::Message::Control(*d, c, down));
                        }
                    }
                    Signal::Multiplier(m) => self.events.send(events::Message::Multiplier(*d, m)),
                }
            }
        }
    }

    fn show(&mut self) {
        let now: Vec<Hardware> = self.open.iter().map(|(_, d)| d.hardware()).collect();
        if now != self.shown {
            self.shown.clone_from(&now);
            (self.tell)(News::Hardware(now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mou_core::hidpp::fake::Fake;

    const FEATURES: [u16; 5] = [0x0005, 0x1004, 0x2201, 0x2121, 0x1b04];

    /// Lets the test look at the device while the driver uses it.
    #[derive(Clone)]
    struct Shared(Rc<RefCell<Fake>>);

    impl Transport for Shared {
        fn send(&mut self, r: &[u8]) -> Result<(), Error> {
            self.0.borrow_mut().send(r)
        }
        fn receive(&mut self, t: Ns) -> Result<Option<Vec<u8>>, Error> {
            self.0.borrow_mut().receive(t)
        }
        fn has_short_report(&self) -> bool {
            true
        }
    }

    fn setup(name: &str, index: u8) -> (Shared, HidPlusPlus<Shared>, Journal, PathBuf) {
        let mut f = Fake::new(&FEATURES);
        f.index = index;
        let f = Shared(Rc::new(RefCell::new(f)));
        let id = Identity { vendor: 0x046d, product: 1, name: "M".into(), serial: None, location: None };
        let d = find_mice(f.clone(), &id, &[DeviceId(5)]).unwrap();
        let file = std::env::temp_dir().join(format!("mou-driver-{}-{name}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        (f, d, Journal::open(&file).0, file)
    }

    #[test]
    fn a_mouse_is_found_directly_and_behind_a_receiver() {
        for index in [DIRECT, 1, 3] {
            let (_, d, ..) = setup("find", index);
            let h = d.hardware();
            assert_eq!(h.name.as_deref(), Some("MX Pretend Mouse 3XY"));
            assert_eq!(h.battery.unwrap().percent, 73);
            assert_eq!(h.dpi.unwrap().1, 1000);
            assert_eq!(h.buttons, [(Button::special(0xc3), "Gesture button".to_string())]);
        }
    }

    #[test]
    fn settings_are_applied_and_taken_back() {
        let (f, mut d, mut j, file) = setup("apply", DIRECT);
        let mode = f.0.borrow().wheel_mode;
        let wanted =
            Wanted { dpi: Some(1610), high_resolution: Some(true), controls: BTreeSet::from([0xc3]) };
        let s = d.apply(&wanted, &mut j).unwrap();
        assert!(matches!(s[..], [Signal::Multiplier(8.0)]));
        assert_eq!((f.0.borrow().dpi, f.0.borrow().diverted.clone()), (1600, vec![0xc3]));
        assert_eq!(d.hardware().high_resolution, Some(true));
        // The originals are on disk by now.
        assert_eq!(Journal::open(&file).0.content().hardware.len(), 3);
        let before = f.0.borrow().sent;
        d.apply(&wanted, &mut j).unwrap();
        assert_eq!(f.0.borrow().sent, before, "nothing is written twice");
        // A rule that no longer applies.
        d.apply(&Wanted { dpi: None, ..wanted }, &mut j).unwrap();
        assert_eq!(f.0.borrow().dpi, 1000);
        d.restore(&mut j);
        assert_eq!((f.0.borrow().wheel_mode, f.0.borrow().diverted.clone()), (mode, vec![]));
        assert!(j.content().is_empty());
    }

    #[test]
    fn special_buttons_are_released_when_the_device_goes() {
        let (f, mut d, mut j, _) = setup("release", DIRECT);
        d.apply(&Wanted { controls: BTreeSet::from([0xc3]), ..Default::default() }, &mut j).unwrap();
        f.0.borrow_mut().event(0x1b04, &[0x00, 0xc3]);
        assert!(matches!(d.poll().unwrap()[..], [Signal::Control(0xc3, true)]));
        assert!(matches!(d.restore(&mut j)[0], Signal::Control(0xc3, false)));
    }
}
