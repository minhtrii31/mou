use super::fake::Fake;
use super::*;

const ALL: [u16; 5] = [NAME, UNIFIED_BATTERY, CONTROLS, HIRES_WHEEL, DPI];

fn open(f: Fake) -> Session<Fake> {
    let i = f.index;
    Session::open(f, i).map_err(|e| e.1).unwrap()
}

#[test]
fn packets() {
    let p = Packet { device: 0xff, feature: 9, function: 3, software: 0x0d, data: vec![1, 2, 3] };
    assert_eq!(p.encode(true), [0x10, 0xff, 9, 0x3d, 1, 2, 3]);
    let long = p.encode(false);
    assert_eq!((long.len(), &long[..7]), (20, &[0x11, 0xff, 9, 0x3d, 1, 2, 3][..]));
    assert_eq!(Packet::parse(&p.encode(true)).unwrap(), p);
    for bad in [&[][..], &[0x10, 1, 2], &[0x20; 20], &[0x11; 19]] {
        assert_eq!(Packet::parse(bad), None);
    }
}

#[test]
fn reads_all_capabilities() {
    let c = open(Fake::new(&ALL)).capabilities().unwrap();
    assert_eq!(c.name.as_deref(), Some("MX Pretend Mouse 3XY"));
    assert!(c.battery);
    let dpi = c.dpi.unwrap();
    assert_eq!((dpi.current, dpi.default), (1000, 1000));
    assert_eq!(dpi.values, DpiValues::Steps { range: 200..=8000, step: 50 });
    assert_eq!(c.wheel, Some(HiresWheel { multiplier: 8, on: false }));
    assert_eq!(c.controls[1], Control { id: 0xc3, divertable: true, is_mouse_button: false });
}

#[test]
fn a_simple_device_shows_only_what_it_has() {
    let mut s = open(Fake::new(&[BATTERY_LEVEL]));
    let c = s.capabilities().unwrap();
    assert_eq!(c, Capabilities { battery: true, ..Default::default() });
    assert_eq!(s.set_dpi(800), Err(Error::Unsupported));
    assert_eq!(s.divert(0xc3, true), Err(Error::Unsupported));
}

#[test]
fn settings_change_only_their_own_bits() {
    let mut s = open(Fake::new(&ALL));
    assert_eq!(s.set_dpi(1600), Ok(1600));
    s.set_hires(true).unwrap();
    assert_eq!(s.transport.wheel_mode, 0x06);
    s.set_hires(false).unwrap();
    assert_eq!(s.transport.wheel_mode, 0x04);
    s.divert(0xc3, true).unwrap();
    assert_eq!(s.transport.diverted, [0xc3]);
    s.divert(0xc3, false).unwrap();
    assert!(s.transport.diverted.is_empty());
}

#[test]
fn a_busy_device_is_asked_again_but_not_forever() {
    let mut f = Fake::new(&ALL);
    f.busy = 2;
    assert!(Session::open(f, DIRECT).is_ok());
    let mut f = Fake::new(&ALL);
    f.busy = 99;
    let (f, e) = Session::open(f, DIRECT).err().unwrap();
    assert_eq!((e, f.sent), (Error::Refused(BUSY), 3));
}

#[test]
fn old_or_missing_devices_are_left_alone() {
    let mut f = Fake::new(&ALL);
    f.version = 1;
    let (f, e) = Session::open(f, DIRECT).err().unwrap();
    // One question and nothing more.
    assert_eq!((e, f.sent), (Error::NoDevice, 1));
    // An empty slot of a receiver.
    let mut f = Fake::new(&ALL);
    f.index = 2;
    let (f, e) = Session::open(f, 1).err().unwrap();
    assert_eq!(e, Error::NoDevice);
    assert!(Session::open(f, 2).is_ok());
}

#[test]
fn devices_without_short_reports() {
    let mut f = Fake::new(&ALL);
    f.short = false;
    assert!(open(f).capabilities().is_ok());
}

#[test]
fn control_events_become_presses_and_releases() {
    let mut s = open(Fake::new(&ALL));
    s.capabilities().unwrap();
    s.transport.event(CONTROLS, &[0, 0xc3]);
    assert_eq!(s.poll(0), Ok(vec![Report::ControlDown(0xc3)]));
    s.transport.event(CONTROLS, &[0, 0xc3, 0, 0xc4]);
    // An answer that arrives in between must not hide the event.
    s.battery().unwrap();
    assert_eq!(s.poll(0), Ok(vec![Report::ControlDown(0xc4)]));
    s.transport.event(CONTROLS, &[0, 0xc4]);
    assert_eq!(s.poll(0), Ok(vec![Report::ControlUp(0xc3)]));
    assert_eq!(s.release_controls(), [Report::ControlUp(0xc4)]);
    s.transport.event(UNIFIED_BATTERY, &[12, 2, 0]);
    let low = Battery { percent: 12, charging: Charging::Discharging };
    assert_eq!(s.poll(0), Ok(vec![Report::Battery(low)]));
}

#[test]
fn reconnecting_releases_controls() {
    let mut s = open(Fake::new(&ALL));
    s.capabilities().unwrap();
    s.transport.event(CONTROLS, &[0, 0xc3]);
    s.poll(0).unwrap();
    s.transport.replies.push_back(vec![SHORT_REPORT, DIRECT, 0x41, 0x04, 0x02, 0, 0]);
    assert_eq!(s.poll(0), Ok(vec![Report::ControlUp(0xc3), Report::Connected]));
}

#[test]
fn batteries() {
    let b = |f, d: &[u8]| battery(f, d).unwrap();
    assert_eq!(b(UNIFIED_BATTERY, &[0, 2, 0]).percent, 20);
    assert_eq!(b(BATTERY_LEVEL, &[90, 0, 3]).charging, Charging::Full);
    assert_eq!(b(BATTERY_VOLTAGE, &[0x0f, 0x0a, 0]).percent, 55);
    assert_eq!((percent_from_voltage(3000), percent_from_voltage(4300)), (0, 100));
    assert_eq!(battery(UNIFIED_BATTERY, &[1]), None);
}

#[test]
fn dpi_values() {
    let list = DpiValues::parse(&[0x03, 0x20, 0x01, 0x90, 0x06, 0x40, 0, 0]).unwrap();
    assert_eq!(list, DpiValues::List(vec![400, 800, 1600]));
    assert_eq!((list.nearest(1000), list.nearest(99_999), list.bounds()), (800, 1600, (400, 1600)));
    let steps = DpiValues::Steps { range: 200..=8000, step: 50 };
    assert_eq!((steps.nearest(1012), steps.nearest(1030), steps.nearest(1)), (1000, 1050, 200));
    assert_eq!(DpiValues::parse(&[0, 0]), None);
    assert_eq!(DpiValues::parse(&[0xe0, 0x32, 0, 0]), None);
}

#[test]
fn a_silent_device_times_out() {
    struct Silent;
    impl Transport for Silent {
        fn send(&mut self, _: &[u8]) -> Result<()> {
            Ok(())
        }
        fn receive(&mut self, _: Ns) -> Result<Option<Vec<u8>>> {
            Ok(None)
        }
        fn has_short_report(&self) -> bool {
            true
        }
    }
    assert_eq!(Session::open(Silent, DIRECT).err().unwrap().1, Error::Timeout);
}
