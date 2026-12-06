// SPDX-License-Identifier: GPL-3.0-or-later
//! The Logitech driver against fake transports (m1-logitech criterion 7).

use famulus_devicedb::logitech::{DeviceType, ReceiverFamily};
use famulus_drivers::clock::Clock;
use famulus_drivers::logitech::channel::{Channel, FeatureTable};
use famulus_drivers::logitech::discovery::{descriptor_kind, device_kind, slug};
use famulus_drivers::logitech::hidpp::{self, Error, Request};
use famulus_drivers::logitech::{LOGITECH, POLL, receiver};
use famulus_drivers::{Cx, DeviceDesc, Driver, DriverError, Session, SessionEvent};
use famulus_hid::Transport;
use famulus_hid::testing::FakeTransport;
use famulus_model::{
    Battery, BatteryState, Choice, Connection, DeviceKind, Group, HidInterface, Kind, Persistence,
    SettingSpec, SupportLevel,
};
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A channel that answers every request with the same error, counting them.
struct Failing {
    error: Error,
    sent: usize,
    table: FeatureTable,
}

impl Failing {
    fn new(error: Error) -> Self {
        Self {
            error,
            sent: 0,
            table: FeatureTable::new(),
        }
    }
}

impl Channel for Failing {
    fn feature(&mut self, _: u16, _: u8, _: &[u8]) -> Result<Vec<u8>, Error> {
        self.sent += 1;
        Err(self.error.clone())
    }

    fn send(&mut self, _: u16, _: u8, _: &[u8]) -> Result<(), Error> {
        self.sent += 1;
        Err(self.error.clone())
    }

    fn register(&mut self, _: u8, _: u8, _: &[u8]) -> Result<Vec<u8>, Error> {
        self.sent += 1;
        Err(self.error.clone())
    }

    fn table(&self) -> &FeatureTable {
        &self.table
    }

    fn table_mut(&mut self) -> &mut FeatureTable {
        &mut self.table
    }

    fn wireless(&self) -> bool {
        true
    }
}

// Keys and kinds

#[test]
fn a_key_is_the_model_name_slugged_without_logitech() {
    assert_eq!(slug("PRO X 2 DEX"), "pro-x-2-dex");
    assert_eq!(
        slug("PRO X Wireless Gaming Headset"),
        "pro-x-wireless-gaming-headset"
    );
    assert_eq!(slug("Logitech PRO Gaming Keyboard"), "pro-gaming-keyboard");
    assert_eq!(
        slug("Marathon Mouse M705 (M-R0009)"),
        "marathon-mouse-m705-m-r0009"
    );
    assert_eq!(slug("  G502 X  PLUS!! "), "g502-x-plus");
    assert_eq!(slug("LogitechPad"), "logitechpad", "only the word Logitech");
}

#[test]
fn mice_trackballs_and_touchpads_are_mice_and_so_on() {
    for (solaar, kind) in [
        ("mouse", DeviceKind::Mouse),
        ("trackball", DeviceKind::Mouse),
        ("touchpad", DeviceKind::Mouse),
        ("keyboard", DeviceKind::Keyboard),
        ("numpad", DeviceKind::Keyboard),
        ("headset", DeviceKind::Headset),
        ("presenter", DeviceKind::Other),
        ("remote control", DeviceKind::Other),
        ("receiver", DeviceKind::Other),
    ] {
        assert_eq!(device_kind(solaar), kind, "{solaar}");
    }
    assert_eq!(descriptor_kind(DeviceType::Trackball), DeviceKind::Mouse);
    assert_eq!(descriptor_kind(DeviceType::Numpad), DeviceKind::Keyboard);
    assert_eq!(descriptor_kind(DeviceType::Headset), DeviceKind::Headset);
    assert_eq!(descriptor_kind(DeviceType::Gamepad), DeviceKind::Other);
}

// Receivers

#[test]
fn a_receiver_that_doesnt_answer_starts_with_nothing_paired() {
    // Solaar reads a request that times out as no answer, and carries on.
    let mut ch = Failing::new(Error::Timeout);
    let started = receiver::start(&mut ch, ReceiverFamily::Lightspeed, None, &|_| false).unwrap();
    assert_eq!(started.max_devices, 1);
    assert_eq!(started.flags, None);
    assert!(started.paired.is_empty());
    assert!(ch.sent >= 5, "every start request is still sent");
}

#[test]
fn a_receiver_that_is_gone_fails_its_start_at_once() {
    let mut ch = Failing::new(Error::Gone);
    let result = receiver::start(&mut ch, ReceiverFamily::Unifying, None, &|_| false);
    assert_eq!(result, Err(Error::Gone));
    assert_eq!(ch.sent, 1);
}

#[test]
fn a_link_going_down_on_a_receiver_that_is_gone_fails() {
    let mut ch = Failing::new(Error::Gone);
    let down = famulus_hid::from_hex("100141 0c 42b840".replace(' ', "").as_str()).unwrap();
    assert_eq!(receiver::connection(&mut ch, &down), Err(Error::Gone));
    let mut ch = Failing::new(Error::Timeout);
    let event = receiver::connection(&mut ch, &down).unwrap().unwrap();
    assert_eq!(
        event.link,
        receiver::Link::Down,
        "a pending flag left unset doesn't matter"
    );
}

// The session: claims

/// A Logitech product ID and interface number.
type At = (u16, i32);

const LIGHTSPEED: At = (0xC54D, 2);
const EX100: At = (0xC517, 1);
const HEADSET: At = (0x0ABA, 3);
const DEX: &str = "pro-x-2-dex";
const HEADSET_KEY: &str = "pro-x-wireless-gaming-headset";

fn interface((product, number): At) -> HidInterface {
    HidInterface {
        id: format!("046d:{product:04x}:{number}"),
        vendor_id: 0x046D,
        product_id: product,
        interface_number: number,
        usage_page: 0xFF00,
        usage: 0x0002,
        manufacturer: "Logitech".into(),
        product: "a receiver".into(),
    }
}

#[test]
#[cfg(not(windows))]
fn claims_receivers_and_usb_devices_from_the_tables_only() {
    assert!(LOGITECH.claims(&interface(LIGHTSPEED)));
    assert!(LOGITECH.claims(&interface(HEADSET)));
    assert!(LOGITECH.claims(&interface(EX100)));
    // Solaar's wired range, on interface 2 only.
    assert!(LOGITECH.claims(&interface((0xC07F, 2))));
    assert!(!LOGITECH.claims(&interface((0xC07F, 0))));
    // The DEX over its cable, listed by Famulus, on interface 2 only.
    assert!(LOGITECH.claims(&interface((0xC0A0, 2))));
    assert!(!LOGITECH.claims(&interface((0xC0A0, 0))));
    // A receiver's other interfaces.
    assert!(!LOGITECH.claims(&interface((0xC54D, 0))));
    // The kernel's node for the DEX behind its receiver has HID++
    // collections too: claiming it would put a second session on the mouse.
    assert!(!LOGITECH.claims(&interface((0x40B8, 2))));
    let mut steelseries = interface((0x1858, 3));
    steelseries.vendor_id = 0x1038;
    assert!(!LOGITECH.claims(&steelseries));
}

#[test]
#[cfg(windows)]
fn claims_nothing_on_windows() {
    assert!(!LOGITECH.claims(&interface(LIGHTSPEED)));
    assert!(!LOGITECH.claims(&interface(HEADSET)));
}

// The session: a rig

/// A clock that moves only when told to.
#[derive(Clone)]
struct FakeClock(Arc<Mutex<Instant>>);

impl FakeClock {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }

    fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }

    fn sleep(&mut self, duration: Duration) {
        self.advance(duration);
    }
}

fn short(index: u8, data: &[u8]) -> Vec<u8> {
    let mut report = vec![hidpp::SHORT, index];
    report.extend_from_slice(data);
    report.resize(hidpp::SHORT_LEN, 0);
    report
}

fn long(index: u8, data: &[u8]) -> Vec<u8> {
    let mut report = vec![hidpp::LONG, index];
    report.extend_from_slice(data);
    report.resize(hidpp::LONG_LEN, 0);
    report
}

/// A request and its answer.
type Exchange = (Vec<u8>, Vec<u8>);

/// A register request to `index`, and its answer: long for a long read.
fn reg_at(index: u8, sub: u8, address: u8, params: &[u8], answer: &[u8]) -> Exchange {
    let out = Request::register(index, sub, address, params).frame();
    let mut data = vec![sub, address];
    data.extend_from_slice(answer);
    let reply = if sub == 0x83 {
        long(index, &data)
    } else {
        short(index, &data)
    };
    (out, reply)
}

/// A register request to the receiver, and its answer.
fn reg(sub: u8, address: u8, params: &[u8], answer: &[u8]) -> Exchange {
    reg_at(hidpp::DIRECT, sub, address, params, answer)
}

/// A register request to the receiver, refused with a HID++ 1.0 error.
fn reg_error(sub: u8, address: u8, params: &[u8], code: u8) -> Exchange {
    let out = Request::register(hidpp::DIRECT, sub, address, params).frame();
    (out, short(hidpp::DIRECT, &[0x8F, sub, address, code]))
}

/// A feature call to `index`, framed long, and its answer.
fn call(index: u8, feature: u8, function: u8, params: &[u8], answer: &[u8]) -> Exchange {
    let out = Request::feature(index, feature, function, params, true).frame();
    let mut data = vec![feature, (function << 4) | hidpp::SOFTWARE_ID];
    data.extend_from_slice(answer);
    (out, long(index, &data))
}

/// A feature call to `index`, framed long, that the receiver answers for:
/// it can't reach the device.
fn unreachable(index: u8, feature: u8, function: u8, params: &[u8]) -> Exchange {
    let out = Request::feature(index, feature, function, params, true).frame();
    let id = (function << 4) | hidpp::SOFTWARE_ID;
    (out, short(index, &[0x8F, feature, id, 0x08]))
}

/// A feature call to `index`, framed long, refused with HID++ 2.0 error `code`.
fn call_error(index: u8, feature: u8, function: u8, params: &[u8], code: u8) -> Exchange {
    let out = Request::feature(index, feature, function, params, true).frame();
    let id = (function << 4) | hidpp::SOFTWARE_ID;
    (out, long(index, &[0xFF, feature, id, code]))
}

/// A ping to `index` with `mark`, answered with a HID++ version.
fn ping(index: u8, mark: u8, major: u8, minor: u8) -> Exchange {
    let out = Request::feature(index, 0x00, 0x1, &[0, 0, mark], false).frame();
    let reply = short(
        index,
        &[0x00, 0x10 | hidpp::SOFTWARE_ID, major, minor, mark],
    );
    (out, reply)
}

struct Rig {
    session: Box<dyn Session>,
    io: FakeTransport,
    clock: FakeClock,
    events: Vec<SessionEvent>,
    unmatched: VecDeque<Vec<u8>>,
}

impl Rig {
    fn new(at: At) -> Self {
        let clock = FakeClock::new();
        let session = LOGITECH.start_with(&interface(at), Box::new(clock.clone()));
        Self {
            session,
            io: FakeTransport::new(),
            clock,
            events: Vec::new(),
            unmatched: VecDeque::new(),
        }
    }

    fn expect(&mut self, (out, reply): Exchange) {
        let io = std::mem::take(&mut self.io);
        self.io = io.expect(&out, &[&reply]);
    }

    /// Expects `out`, and leaves it unanswered.
    fn silent(&mut self, (out, _): Exchange) {
        let io = std::mem::take(&mut self.io);
        self.io = io.expect(&out, &[]);
    }

    /// A report from the interface, unasked.
    fn input(&mut self, report: &[u8]) {
        let io = std::mem::take(&mut self.io);
        self.io = io.input(report);
    }

    fn with<T>(&mut self, f: impl FnOnce(&mut dyn Session, &mut Cx) -> T) -> T {
        let mut cx = Cx::new(&mut self.io, &mut self.events, &mut self.unmatched);
        f(self.session.as_mut(), &mut cx)
    }

    /// Hands the session every report nobody was waiting for, as the worker
    /// does, until the interface has nothing more; then the events.
    fn done(&mut self) -> Vec<SessionEvent> {
        loop {
            let report = match self.unmatched.pop_front() {
                Some(report) => report,
                None => match self.io.read(self.clock.now()) {
                    Ok(report) => report,
                    Err(_) => break,
                },
            };
            self.with(|session, cx| session.report(cx, &report));
        }
        self.io.assert_done();
        std::mem::take(&mut self.events)
    }

    fn start(&mut self) -> Vec<SessionEvent> {
        self.with(|session, cx| session.start(cx));
        self.done()
    }

    fn check(&mut self, key: &str) -> Vec<SessionEvent> {
        self.with(|session, cx| session.check(cx, key));
        self.done()
    }

    fn timer(&mut self) -> Vec<SessionEvent> {
        self.with(|session, cx| session.timer(cx));
        self.done()
    }

    fn read(
        &mut self,
        key: &str,
        setting: &str,
    ) -> (Result<Value, DriverError>, Vec<SessionEvent>) {
        let got = self.with(|session, cx| session.read(cx, key, setting));
        (got, self.done())
    }

    fn write(
        &mut self,
        key: &str,
        setting: &str,
        value: Value,
    ) -> (Result<Value, DriverError>, Vec<SessionEvent>) {
        let got = self.with(|session, cx| session.write(cx, key, setting, &value));
        (got, self.done())
    }

    fn probe(&mut self, key: &str) -> Value {
        let probe = self.with(|session, cx| session.probe(cx, key));
        self.io.assert_done();
        probe
    }
}

/// What a device's discovery finds: its features from index 1, its name and
/// its HID++ 2.0 kind.
struct Model {
    features: &'static [(u16, u8, u8)],
    name: &'static str,
    kind: u8,
}

/// The DEX, as the tests have it: the feature set, firmware, name, and
/// reconnections.
const DEX_MODEL: Model = Model {
    features: &[
        (0x0001, 0, 2),
        (0x0003, 0, 4),
        (0x0005, 0, 0),
        (0x1D4B, 0, 0),
    ],
    name: "PRO X 2 DEX",
    kind: 3,
};
const DEX_WPID: u16 = 0x40B8;
/// The DEX's 0x1D4B index in [`DEX_MODEL`].
const DEX_RECONNECTION: u8 = 4;

/// The firmware entry every test device reports.
const FIRMWARE: &[u8] = &[0x00, b'M', b'P', b'M', 0x29, 0x01, 0x00, 0x32, 0x00];

/// The requests a discovery of `model` at `index` sends, with their answers.
fn discovery(rig: &mut Rig, index: u8, model: &Model) {
    let at = |id: u16| {
        model
            .features
            .iter()
            .position(|f| f.0 == id)
            .map(|i| i as u8 + 1)
    };
    let set = at(0x0001).expect("the feature set");
    let (_, set_flags, set_version) = model.features[usize::from(set) - 1];
    rig.expect(call(
        index,
        0x00,
        0,
        &[0x00, 0x01],
        &[set, set_flags, set_version],
    ));
    rig.expect(call(index, set, 0, &[], &[model.features.len() as u8]));
    for (i, &(id, flags, version)) in model.features.iter().enumerate() {
        let i = i as u8 + 1;
        if i != set {
            let [hi, lo] = id.to_be_bytes();
            if set_version == 0 {
                // A version 0 feature set reports no versions; the root does.
                rig.expect(call(index, set, 1, &[i], &[hi, lo, flags, 0]));
                rig.expect(call(index, 0x00, 0, &[hi, lo], &[i, flags, version]));
            } else {
                rig.expect(call(index, set, 1, &[i], &[hi, lo, flags, version]));
            }
        }
    }
    if let Some(name) = at(0x0005) {
        let text = model.name.as_bytes();
        rig.expect(call(index, name, 0, &[], &[text.len() as u8]));
        for offset in (0..text.len()).step_by(16) {
            let end = (offset + 16).min(text.len());
            rig.expect(call(index, name, 1, &[offset as u8], &text[offset..end]));
        }
        rig.expect(call(index, name, 2, &[], &[model.kind]));
    }
    if let Some(firmware) = at(0x0003) {
        rig.expect(call(index, firmware, 0, &[], &[1]));
        rig.expect(call(index, firmware, 1, &[0], FIRMWARE));
    }
}

/// A Lightspeed receiver's start, with devices paired from slot 1 on: each
/// a wpid, and a codename if it has no descriptor.
fn lightspeed_start(rig: &mut Rig, paired: &[(u16, Option<&str>)]) {
    rig.expect(reg(0x83, 0xB5, &[0x03], &[0x03, 0, 0, 0, 0, 0, 2]));
    rig.expect(reg(0x80, 0x03, &[0xFF], &[]));
    rig.expect(reg(0x80, 0x00, &[0x00, 0x09, 0x00], &[]));
    rig.expect(reg(0x81, 0x00, &[], &[0x00, 0x09, 0x00]));
    rig.expect(reg(0x81, 0x02, &[], &[0x00, paired.len() as u8, 0x00]));
    for (slot, &(wpid, codename)) in (1u8..).zip(paired) {
        let [hi, lo] = wpid.to_be_bytes();
        rig.expect(reg(
            0x83,
            0xB5,
            &[0x1F + slot],
            &[0x1F + slot, 0, 8, hi, lo, 0, 0, 2],
        ));
        rig.expect(reg(0x83, 0xB5, &[0x2F + slot], &[0x2F + slot]));
        match codename {
            Some(name) => {
                let mut answer = vec![0x3F + slot, name.len() as u8];
                answer.extend_from_slice(name.as_bytes());
                rig.expect(reg(0x83, 0xB5, &[0x3F + slot], &answer));
            }
            None if famulus_devicedb::logitech::tables().by_wpid(wpid).is_none() => {
                rig.expect(reg_error(0x83, 0xB5, &[0x3F + slot], 0x02));
            }
            None => {}
        }
    }
    rig.expect(reg(0x80, 0x02, &[0x02], &[]));
    receiver_firmware(rig);
}

/// The receiver's firmware: 12.09.B001F, and no other layer.
fn receiver_firmware(rig: &mut Rig) {
    rig.expect(reg(0x81, 0xF1, &[0x01], &[0x01, 0x12, 0x09]));
    rig.expect(reg(0x81, 0xF1, &[0x02], &[0x02, 0x00, 0x1F]));
    rig.expect(reg_error(0x81, 0xF1, &[0x04], 0x02));
    rig.expect(reg_error(0x81, 0xF1, &[0x03], 0x02));
}

/// A HID++ 1.0 connection notification for `slot`: link up or down.
fn link(slot: u8, wpid: u16, up: bool) -> Vec<u8> {
    let [hi, lo] = wpid.to_be_bytes();
    let flags = if up { 0x02 } else { 0x42 };
    short(slot, &[0x41, 0x0C, flags, lo, hi])
}

fn appeared(events: &[SessionEvent]) -> Vec<&DeviceDesc> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::Appeared(desc) => Some(desc),
            _ => None,
        })
        .collect()
}

fn detail<'a>(desc: &'a DeviceDesc, label: &str) -> Option<&'a str> {
    desc.details
        .iter()
        .find(|(l, _)| l == label)
        .map(|(_, v)| v.as_str())
}

fn online(key: &str) -> SessionEvent {
    SessionEvent::Online {
        key: key.into(),
        values: Map::new(),
    }
}

/// A started Lightspeed rig with the DEX paired in slot 1, offline.
fn dex_paired() -> Rig {
    let mut rig = Rig::new(LIGHTSPEED);
    lightspeed_start(&mut rig, &[(DEX_WPID, None)]);
    rig.start();
    rig
}

/// The DEX's link coming up for the first time: ping, then discovery.
fn dex_comes_online(rig: &mut Rig, mark: u8) -> Vec<SessionEvent> {
    rig.input(&link(1, DEX_WPID, true));
    rig.expect(ping(1, mark, 4, 2));
    discovery(rig, 1, &DEX_MODEL);
    rig.done()
}

// The session: receivers

#[test]
fn a_receiver_start_reports_paired_devices_as_appeared_not_online() {
    let mut rig = Rig::new(LIGHTSPEED);
    lightspeed_start(&mut rig, &[(DEX_WPID, None)]);
    let events = rig.start();
    assert_eq!(events.len(), 1, "{events:?}");
    let desc = appeared(&events)[0];
    assert_eq!(desc.key, DEX);
    assert_eq!(desc.name, "PRO X 2 DEX");
    assert_eq!(desc.kind, DeviceKind::Mouse);
    assert_eq!(desc.support, SupportLevel::Verified);
    assert_eq!(desc.connection, Some(Connection::Wireless));
    assert_eq!(desc.via, None, "the receiver isn't a device");
    assert!(desc.settings.is_empty(), "settings come from discovery");
    assert_eq!(
        detail(desc, "Receiver"),
        Some("Lightspeed Receiver (046d:c54d)")
    );
    assert_eq!(detail(desc, "Receiver firmware"), Some("12.09.B001F"));
}

#[test]
fn a_link_coming_up_discovers_the_device_and_reports_it_online() {
    let mut rig = dex_paired();
    let events = dex_comes_online(&mut rig, 1);
    assert_eq!(events.len(), 2, "{events:?}");
    let SessionEvent::Described(desc) = &events[0] else {
        panic!("described first: {events:?}")
    };
    assert_eq!(desc.key, DEX);
    assert_eq!(detail(desc, "Protocol"), Some("HID++ 4.2"));
    assert_eq!(detail(desc, "Firmware"), Some("MPM 29.01.B0032"));
    assert_eq!(events[1], online(DEX));
}

#[test]
fn a_device_is_online_only_after_a_real_request() {
    let mut rig = dex_paired();
    rig.input(&link(1, DEX_WPID, true));
    // The ping answers, but the device doesn't.
    rig.expect(ping(1, 1, 4, 2));
    rig.silent(call(1, 0x00, 0, &[0x00, 0x01], &[]));
    assert_eq!(rig.done(), []);
}

#[test]
fn an_incomplete_discovery_is_redone_from_the_root() {
    let mut rig = dex_paired();
    rig.input(&link(1, DEX_WPID, true));
    rig.expect(ping(1, 1, 4, 2));
    // A version 2 feature set, as in DEX_MODEL.
    rig.expect(call(1, 0x00, 0, &[0x00, 0x01], &[1, 0, 2]));
    rig.expect(call(1, 1, 0, &[], &[4]));
    for (i, id) in [(2u8, 0x0003u16), (3, 0x0005), (4, 0x1D4B)] {
        let [hi, lo] = id.to_be_bytes();
        rig.expect(call(1, 1, 1, &[i], &[hi, lo, 0, 0]));
    }
    // The name's length never comes.
    rig.silent(call(1, 3, 0, &[], &[]));
    assert_eq!(rig.done(), []);

    // Next time, from the root again; the protocol is known by now.
    rig.input(&link(1, DEX_WPID, true));
    discovery(&mut rig, 1, &DEX_MODEL);
    let events = rig.done();
    assert!(
        matches!(events[0], SessionEvent::Described(_)),
        "{events:?}"
    );
    assert_eq!(events[1], online(DEX));
}

#[test]
fn a_link_going_down_reports_offline_and_unpairing_gone() {
    let mut rig = dex_paired();
    dex_comes_online(&mut rig, 1);
    rig.input(&link(1, DEX_WPID, false));
    rig.expect(reg(0x80, 0x03, &[0xFF], &[]));
    assert_eq!(rig.done(), [SessionEvent::Offline { key: DEX.into() }]);
    rig.input(&short(1, &[0x40, 0x02]));
    assert_eq!(rig.done(), [SessionEvent::Gone { key: DEX.into() }]);
}

#[test]
fn a_reconnection_from_0x1d4b_runs_the_online_sequence() {
    let mut rig = dex_paired();
    dex_comes_online(&mut rig, 1);
    // Reconfiguration asked for, powered on: function 0 of 0x1D4B.
    rig.input(&long(1, &[DEX_RECONNECTION, 0x00, 0x01, 0x01, 0x01]));
    // Discovered already: one real request is enough.
    rig.expect(call(1, 0x00, 0, &[0x00, 0x01], &[1, 0, 0]));
    assert_eq!(rig.done(), [online(DEX)]);
}

#[test]
fn check_tries_the_online_sequence_for_an_offline_device() {
    let mut rig = dex_paired();
    rig.expect(ping(1, 1, 4, 2));
    discovery(&mut rig, 1, &DEX_MODEL);
    let events = rig.check(DEX);
    assert!(
        matches!(events[0], SessionEvent::Described(_)),
        "{events:?}"
    );
    assert_eq!(events[1], online(DEX));
    // Online: nothing to check.
    assert_eq!(rig.check(DEX), []);
}

#[test]
fn a_device_in_neither_table_appears_when_it_first_answers() {
    let mut rig = Rig::new(LIGHTSPEED);
    lightspeed_start(&mut rig, &[(0x40FF, None)]);
    assert_eq!(rig.start(), []);

    rig.input(&link(1, 0x40FF, true));
    rig.expect(ping(1, 1, 4, 5));
    let model = Model {
        features: &[(0x0001, 0, 2), (0x0005, 0, 0)],
        name: "G Mystery Mouse",
        kind: 3,
    };
    discovery(&mut rig, 1, &model);
    let events = rig.done();
    assert_eq!(events.len(), 2, "{events:?}");
    let desc = appeared(&events)[0];
    assert_eq!(desc.key, "g-mystery-mouse");
    assert_eq!(desc.name, "G Mystery Mouse");
    assert_eq!(desc.kind, DeviceKind::Mouse);
    assert_eq!(desc.support, SupportLevel::Reported);
    assert_eq!(events[1], online("g-mystery-mouse"));
}

#[test]
fn a_second_identical_device_gets_hash_2() {
    let mut rig = Rig::new(LIGHTSPEED);
    lightspeed_start(&mut rig, &[(DEX_WPID, None), (DEX_WPID, None)]);
    let events = rig.start();
    let keys: Vec<&str> = appeared(&events).iter().map(|d| d.key.as_str()).collect();
    assert_eq!(keys, [DEX, "pro-x-2-dex#2"]);
}

#[test]
fn a_27mhz_device_appears_from_its_connection_notification() {
    let mut rig = Rig::new(EX100);
    rig.expect(reg(0x80, 0x03, &[0xFF], &[]));
    rig.expect(reg(0x80, 0x00, &[0x00, 0x09, 0x00], &[]));
    rig.expect(reg(0x81, 0x00, &[], &[0x00, 0x09, 0x00]));
    rig.expect(reg(0x81, 0x02, &[], &[0x00, 0x01, 0x00]));
    rig.expect(reg(0x80, 0x02, &[0x02], &[]));
    rig.expect(reg_error(0x81, 0xF1, &[0x01], 0x02));
    assert_eq!(rig.start(), []);

    // The EX100 keyboard, in slot 3: its descriptor says HID++ 1.0, so it
    // isn't pinged, and coming online turns on its notifications.
    rig.input(&short(3, &[0x41, 0x02, 0x00, 0x00, 0x65]));
    rig.expect(reg_at(3, 0x80, 0x00, &[0x10, 0x02, 0x04], &[]));
    rig.expect(reg_at(3, 0x81, 0x00, &[], &[0x10, 0x02, 0x04]));
    // Its descriptor lists battery register 0x07: full, discharging.
    rig.expect(reg_at(3, 0x81, 0x07, &[], &[0x07, 0x00, 0x00]));
    let events = rig.done();
    assert_eq!(events.len(), 4, "{events:?}");
    let desc = appeared(&events)[0];
    assert_eq!(desc.key, "wireless-keyboard-ex100");
    assert_eq!(desc.kind, DeviceKind::Keyboard);
    assert!(matches!(events[1], SessionEvent::Described(_)));
    assert_eq!(events[2], online("wireless-keyboard-ex100"));
    assert_eq!(
        events[3],
        battery(
            "wireless-keyboard-ex100",
            Some(90),
            BatteryState::Discharging,
            None
        )
    );
}

// The session: a device on its own USB interface

const HEADSET_MODEL: Model = Model {
    features: &[(0x0001, 0, 0), (0x0005, 0, 0), (0x1F20, 0, 0)],
    name: "PRO X Wireless Gaming Headset",
    kind: 0x08,
};
/// The headset's 0x1F20 index in [`HEADSET_MODEL`].
const HEADSET_ADC: u8 = 3;
/// 3950 mV, discharging: Solaar's 74%.
const HEADSET_MEASUREMENT: &[u8] = &[0x0F, 0x6E, 0x01];

fn headset_battery() -> SessionEvent {
    battery(HEADSET_KEY, Some(74), BatteryState::Discharging, Some(3950))
}

/// The headset's battery read, answered with [`HEADSET_MEASUREMENT`].
fn headset_measured() -> Exchange {
    call(hidpp::DIRECT, HEADSET_ADC, 0, &[], HEADSET_MEASUREMENT)
}

/// A headset session, started and online.
fn headset_online() -> Rig {
    let mut rig = Rig::new(HEADSET);
    // Its descriptor gives the protocol: no ping.
    discovery(&mut rig, hidpp::DIRECT, &HEADSET_MODEL);
    rig.expect(headset_measured());
    let events = rig.start();
    assert_eq!(events.len(), 4, "{events:?}");
    let desc = appeared(&events)[0];
    assert_eq!(desc.key, HEADSET_KEY);
    assert_eq!(desc.kind, DeviceKind::Headset);
    assert_eq!(desc.connection, Some(Connection::Wireless));
    assert_eq!(desc.support, SupportLevel::Verified);
    assert_eq!(detail(desc, "USB ID"), Some("046d:0aba"));
    assert!(matches!(events[1], SessionEvent::Described(_)));
    assert_eq!(events[2], online(HEADSET_KEY));
    assert_eq!(events[3], headset_battery());
    rig
}

#[test]
fn a_headset_on_its_own_interface_is_checked_every_60_s() {
    let mut rig = headset_online();
    let started = rig.clock.now();
    assert_eq!(rig.session.next_timer(), Some(started + POLL));

    // A battery read, the same as before: nothing to report.
    rig.clock.advance(POLL);
    rig.expect(headset_measured());
    assert_eq!(rig.timer(), []);
    assert_eq!(rig.session.next_timer(), Some(started + POLL * 2));

    // Switched off: the dongle answers for it, with an error.
    rig.clock.advance(POLL);
    rig.expect(call_error(hidpp::DIRECT, HEADSET_ADC, 0, &[], 0x05));
    assert_eq!(
        rig.timer(),
        [SessionEvent::Offline {
            key: HEADSET_KEY.into()
        }]
    );

    // On again.
    rig.clock.advance(POLL);
    rig.expect(headset_measured());
    assert_eq!(rig.timer(), [online(HEADSET_KEY), headset_battery()]);
}

#[test]
fn a_headset_gone_inactive_is_offline_until_a_measurement() {
    let mut rig = headset_online();
    rig.input(&long(hidpp::DIRECT, &[HEADSET_ADC, 0x00, 0, 0, 0]));
    assert_eq!(
        rig.done(),
        [SessionEvent::Offline {
            key: HEADSET_KEY.into()
        }]
    );
    rig.input(&long(hidpp::DIRECT, &[HEADSET_ADC, 0x00, 0x0F, 0x6E, 0x01]));
    rig.expect(headset_measured());
    assert_eq!(rig.done(), [online(HEADSET_KEY), headset_battery()]);
}

/// The headset with its audio settings, and the auto-off its 0x1F20
/// offers from version 2.
const HEADSET_AUDIO_MODEL: Model = Model {
    features: &[
        (0x0001, 0, 0),
        (0x0005, 0, 0),
        (0x1F20, 0, 2),
        (0x8300, 0, 0),
        (0x8310, 0, 0),
    ],
    name: "PRO X Wireless Gaming Headset",
    kind: 0x08,
};
const SIDETONE: u8 = 4;
const EQUALIZER: u8 = 5;

#[test]
fn the_headsets_sidetone_equalizer_and_auto_off_have_their_roles() {
    let mut rig = Rig::new(HEADSET);
    discovery(&mut rig, hidpp::DIRECT, &HEADSET_AUDIO_MODEL);
    // Five bands, 6 dB either way.
    rig.expect(call(hidpp::DIRECT, EQUALIZER, 0, &[], &[5, 6, 0, 0, 0]));
    rig.expect(call(
        hidpp::DIRECT,
        EQUALIZER,
        1,
        &[0],
        &[
            0, 0x00, 0x64, 0x01, 0x2C, 0x03, 0xE8, 0x0B, 0xB8, 0x27, 0x10,
        ],
    ));
    rig.expect(headset_measured());
    // Sidetone 60, the equalizer flat but its first band, off after 30 minutes.
    rig.expect(call(hidpp::DIRECT, SIDETONE, 0, &[], &[60]));
    rig.expect(call(hidpp::DIRECT, EQUALIZER, 2, &[0], &[0xFE, 0, 0, 0, 0]));
    rig.expect(call(hidpp::DIRECT, HEADSET_ADC, 1, &[], &[30]));
    let events = rig.start();
    // A device on its own interface appears first, then is described.
    assert!(matches!(events[0], SessionEvent::Appeared(_)), "{events:?}");
    let desc = described(&events[1..]);
    let ids: Vec<&str> = desc.settings.iter().map(|s| s.id.as_str()).collect();
    // In Solaar's order.
    assert_eq!(ids, ["sidetone", "equalizer", "adc_power_management"]);
    for (id, role, group) in [
        ("adc_power_management", "sleep_timer", Group::Power),
        ("sidetone", "sidetone", Group::Audio),
        ("equalizer", "equalizer", Group::Audio),
    ] {
        let spec = setting(desc, id);
        assert_eq!(spec.role.as_deref(), Some(role), "{id}");
        assert_eq!(spec.group, group, "{id}");
    }
    let eq = setting(desc, "equalizer");
    assert_eq!(eq.kind, Kind::MultiRange);
    assert_eq!((eq.minimum, eq.maximum), (-6, 6));
    assert_eq!(eq.keys.len(), 5);
    assert_eq!(
        events[2],
        SessionEvent::Online {
            key: HEADSET_KEY.into(),
            values: values(&[
                ("sidetone", json!(60)),
                (
                    "equalizer",
                    json!([[0, -2], [1, 0], [2, 0], [3, 0], [4, 0]])
                ),
                ("adc_power_management", json!(30)),
            ]),
        }
    );
}

/// The DEX, as if it could switch between hosts.
const HOSTS_MODEL: Model = Model {
    features: &[(0x0001, 0, 2), (0x0005, 0, 0), (0x1814, 0, 0)],
    name: "PRO X 2 DEX",
    kind: 3,
};
const CHANGE_HOST: u8 = 3;

#[test]
fn change_host_is_sent_without_waiting_and_not_read_back() {
    let mut rig = dex_paired();
    rig.input(&link(1, DEX_WPID, true));
    rig.expect(ping(1, 1, 4, 2));
    discovery(&mut rig, 1, &HOSTS_MODEL);
    // Three hosts; this is the second. Then its value.
    rig.expect(call(1, CHANGE_HOST, 0, &[], &[3, 1]));
    rig.expect(call(1, CHANGE_HOST, 0, &[], &[3, 1]));
    let events = rig.done();
    let desc = described(&events);
    let spec = setting(desc, "change-host");
    assert_eq!(spec.persistence, Persistence::Volatile);
    assert!(spec.readable);
    // The device names no hosts: this one gets the computer's name.
    let labels: Vec<&str> = spec.choices.iter().map(|c| c.1.as_str()).collect();
    assert_eq!((labels[0], labels[2]), ("1", "3"), "{labels:?}");
    assert!(labels[1].starts_with('2'), "{labels:?}");

    // Off to the first host: no reply, and nothing to read back.
    rig.silent(call(1, CHANGE_HOST, 1, &[0], &[]));
    assert_eq!(
        rig.write(DEX, "change-host", json!(0)),
        (Ok(json!(0)), vec![])
    );
}

/// The DEX, as if it had a lit logo.
const ZONES_MODEL: Model = Model {
    features: &[(0x0001, 0, 2), (0x0005, 0, 0), (0x8070, 0, 0)],
    name: "PRO X 2 DEX",
    kind: 3,
};
const LED_EFFECTS: u8 = 3;

#[test]
fn zone_effects_have_the_lighting_role() {
    let mut rig = dex_paired();
    rig.input(&link(1, DEX_WPID, true));
    rig.expect(ping(1, 1, 4, 2));
    discovery(&mut rig, 1, &ZONES_MODEL);
    // One zone, which reports its effect: the logo, which can be static.
    rig.expect(call(1, LED_EFFECTS, 0, &[], &[1, 0, 0, 0, 1]));
    rig.expect(call(1, LED_EFFECTS, 1, &[0, 0xFF, 0], &[0, 0, 2, 1]));
    rig.expect(call(1, LED_EFFECTS, 2, &[0, 0, 0], &[0, 0, 0, 1]));
    // LED control is on, and the logo is red.
    rig.expect(call(1, LED_EFFECTS, 7, &[], &[1]));
    rig.expect(call(1, LED_EFFECTS, 14, &[0], &[0, 0xFF, 0, 0, 0]));
    let events = rig.done();
    let desc = described(&events);
    let ids: Vec<&str> = desc.settings.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["led_control", "led_zone_2"]);
    let zone = setting(desc, "led_zone_2");
    assert_eq!(zone.role.as_deref(), Some("lighting"));
    assert_eq!(zone.group, Group::Lighting);
    let control = setting(desc, "led_control");
    assert_eq!(control.role, None);
    assert_eq!(control.group, Group::Lighting);
}

#[test]
fn a_receiver_session_needs_no_timer() {
    let rig = dex_paired();
    assert_eq!(rig.session.next_timer(), None);
}

// The session: probe

#[test]
fn a_probe_names_the_connection_and_features_but_no_serial_numbers() {
    let mut rig = dex_paired();
    dex_comes_online(&mut rig, 1);
    let probe = rig.probe(DEX);
    assert_eq!(probe["key"], DEX);
    assert_eq!(probe["support"], "verified");
    assert_eq!(probe["descriptor"], "PRO X 2 DEX");
    assert_eq!(probe["protocol"], "4.2");
    assert_eq!(probe["online"], true);
    assert_eq!(probe["connection"]["receiver"], "Lightspeed Receiver");
    assert_eq!(probe["connection"]["family"], "lightspeed");
    assert_eq!(probe["connection"]["usb"], "046d:c54d");
    assert_eq!(probe["connection"]["slot"], 1);
    assert_eq!(probe["connection"]["wpid"], "40b8");
    assert_eq!(probe["features"][1], serde_json::json!(["0001", 1, 0, 2]));
    assert_eq!(
        probe["firmware"],
        serde_json::json!([["firmware", "MPM", "29.01.B0032", null]])
    );
    let text = probe.to_string().to_lowercase();
    assert!(!text.contains("serial") && !text.contains("unit"), "{text}");
}

// The session: battery

fn battery(
    key: &str,
    level: Option<u8>,
    state: BatteryState,
    voltage_mv: Option<u32>,
) -> SessionEvent {
    SessionEvent::Battery {
        key: key.into(),
        battery: Some(Battery {
            level,
            state,
            voltage_mv,
        }),
    }
}

/// The DEX with battery status (0x1000), at index 5.
const DEX_BATTERY_MODEL: Model = Model {
    features: &[
        (0x0001, 0, 2),
        (0x0003, 0, 4),
        (0x0005, 0, 0),
        (0x1D4B, 0, 0),
        (0x1000, 0, 0),
    ],
    name: "PRO X 2 DEX",
    kind: 3,
};
const DEX_STATUS: u8 = 5;

/// A battery status read from the DEX: level, next level, status.
fn dex_status(answer: [u8; 3]) -> Exchange {
    call(1, DEX_STATUS, 0, &[], &answer)
}

/// A battery status event from the DEX.
fn dex_status_event(data: [u8; 3]) -> Vec<u8> {
    long(1, &[DEX_STATUS, 0x00, data[0], data[1], data[2]])
}

/// The DEX, with a battery, online at 75%.
fn dex_with_battery() -> Rig {
    let mut rig = dex_paired();
    rig.input(&link(1, DEX_WPID, true));
    rig.expect(ping(1, 1, 4, 2));
    discovery(&mut rig, 1, &DEX_BATTERY_MODEL);
    rig.expect(dex_status([75, 50, 0x00]));
    let events = rig.done();
    assert!(
        matches!(events[0], SessionEvent::Described(_)),
        "{events:?}"
    );
    assert_eq!(
        events[1..],
        [
            online(DEX),
            battery(DEX, Some(75), BatteryState::Discharging, None)
        ]
    );
    rig
}

#[test]
fn coming_online_reads_the_battery_and_reports_it_after_online() {
    dex_with_battery();
}

#[test]
fn once_discovered_a_battery_read_is_the_real_request() {
    let mut rig = dex_with_battery();
    rig.input(&long(1, &[DEX_RECONNECTION, 0x00, 0x01, 0x01, 0x01]));
    rig.expect(dex_status([70, 50, 0x00]));
    assert_eq!(
        rig.done(),
        [
            online(DEX),
            battery(DEX, Some(70), BatteryState::Discharging, None)
        ]
    );
}

#[test]
fn a_battery_event_is_reported_and_a_missing_level_kept() {
    let mut rig = dex_with_battery();
    rig.input(&dex_status_event([60, 50, 0x01]));
    assert_eq!(
        rig.done(),
        [battery(DEX, Some(60), BatteryState::Charging, None)]
    );
    // No level: the last one stays.
    rig.input(&dex_status_event([0, 0, 0x00]));
    assert_eq!(
        rig.done(),
        [battery(DEX, Some(60), BatteryState::Discharging, None)]
    );
    // The same again: nothing to report.
    rig.input(&dex_status_event([60, 50, 0x00]));
    assert_eq!(rig.done(), []);
}

#[test]
fn a_battery_event_from_an_offline_device_brings_it_online() {
    let mut rig = dex_with_battery();
    rig.input(&link(1, DEX_WPID, false));
    rig.expect(reg(0x80, 0x03, &[0xFF], &[]));
    assert_eq!(rig.done(), [SessionEvent::Offline { key: DEX.into() }]);
    rig.input(&dex_status_event([74, 50, 0x00]));
    rig.expect(dex_status([74, 50, 0x00]));
    assert_eq!(
        rig.done(),
        [
            online(DEX),
            battery(DEX, Some(74), BatteryState::Discharging, None)
        ]
    );
}

#[test]
fn a_probe_has_the_raw_battery_reply() {
    let mut rig = dex_with_battery();
    let probe = rig.probe(DEX);
    let mut reply = vec![75, 50, 0x00];
    reply.resize(16, 0);
    assert_eq!(probe["battery"], famulus_hid::to_hex(&reply));
}

// The session: settings

/// The DEX with smart shift (0x2110) and the MR key (0x8030), as a test
/// model: a ratchet choice and a speed range, and a write-only toggle.
const SCROLL_MODEL: Model = Model {
    features: &[
        (0x0001, 0, 2),
        (0x0005, 0, 0),
        (0x2110, 0, 0),
        (0x8030, 0, 0),
    ],
    name: "PRO X 2 DEX",
    kind: 3,
};
const SMART_SHIFT: u8 = 3;
const MR: u8 = 4;

fn values(pairs: &[(&str, Value)]) -> Map<String, Value> {
    pairs
        .iter()
        .map(|(id, value)| (id.to_string(), value.clone()))
        .collect()
}

fn setting<'a>(desc: &'a DeviceDesc, id: &str) -> &'a SettingSpec {
    desc.settings
        .iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("no setting {id}"))
}

fn described(events: &[SessionEvent]) -> &DeviceDesc {
    match &events[0] {
        SessionEvent::Described(desc) => desc,
        other => panic!("{other:?}"),
    }
}

/// The DEX with [`SCROLL_MODEL`], online: ratcheted, smart shift at 10.
fn dex_with_settings() -> (Rig, DeviceDesc) {
    let mut rig = dex_paired();
    rig.input(&link(1, DEX_WPID, true));
    rig.expect(ping(1, 1, 4, 2));
    discovery(&mut rig, 1, &SCROLL_MODEL);
    // Every readable setting, in order: the ratchet, then smart shift.
    rig.expect(call(1, SMART_SHIFT, 0, &[], &[2, 10]));
    rig.expect(call(1, SMART_SHIFT, 0, &[], &[2, 10]));
    let events = rig.done();
    assert_eq!(events.len(), 2, "{events:?}");
    let desc = described(&events).clone();
    let ids: Vec<&str> = desc.settings.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["scroll-ratchet", "smart-shift", "mr-key-led"]);
    assert_eq!(
        events[1],
        SessionEvent::Online {
            key: DEX.into(),
            values: values(&[("scroll-ratchet", json!(2)), ("smart-shift", json!(10))]),
        }
    );
    (rig, desc)
}

#[test]
fn discovery_finds_the_settings_and_online_carries_their_values() {
    dex_with_settings();
}

#[test]
fn settings_are_kept_by_the_host_grouped_by_name_and_readable_as_in_solaar() {
    let (_, desc) = dex_with_settings();
    let ratchet = setting(&desc, "scroll-ratchet");
    assert_eq!(ratchet.kind, Kind::Choice);
    assert_eq!(ratchet.label, "Scroll Wheel Ratcheted");
    assert_eq!(
        ratchet.choices,
        [
            Choice(json!(1), "Freespinning".into()),
            Choice(json!(2), "Ratcheted".into())
        ]
    );
    let speed = setting(&desc, "smart-shift");
    assert_eq!(
        (speed.kind, speed.minimum, speed.maximum, speed.step),
        (Kind::Range, 1, 50, 1)
    );
    // Solaar can't read the MR key's LED: it's write-only.
    let mr = setting(&desc, "mr-key-led");
    assert_eq!(mr.kind, Kind::Toggle);
    assert!(!mr.readable);
    assert!(ratchet.readable && speed.readable);
    for spec in &desc.settings {
        assert_eq!(spec.persistence, Persistence::Host, "{}", spec.id);
        assert_eq!(spec.role, None, "{}", spec.id);
    }
    assert_eq!(
        (ratchet.group, speed.group, mr.group),
        (Group::Input, Group::Input, Group::Lighting)
    );
}

#[test]
fn a_read_asks_the_device() {
    let (mut rig, _) = dex_with_settings();
    rig.expect(call(1, SMART_SHIFT, 0, &[], &[1, 10]));
    assert_eq!(rig.read(DEX, "scroll-ratchet"), (Ok(json!(1)), vec![]));
}

#[test]
fn a_write_is_read_back_and_the_value_read_returned() {
    let (mut rig, _) = dex_with_settings();
    // Solaar reads a range before writing it.
    rig.expect(call(1, SMART_SHIFT, 0, &[], &[2, 10]));
    rig.expect(call(1, SMART_SHIFT, 1, &[0, 25], &[0, 25]));
    // The device keeps 24.
    rig.expect(call(1, SMART_SHIFT, 0, &[], &[2, 24]));
    assert_eq!(
        rig.write(DEX, "smart-shift", json!(25)),
        (Ok(json!(24)), vec![])
    );
}

#[test]
fn a_write_only_setting_returns_what_was_written() {
    let (mut rig, _) = dex_with_settings();
    rig.expect(call(1, MR, 0, &[1], &[1]));
    assert_eq!(
        rig.write(DEX, "mr-key-led", json!(true)),
        (Ok(json!(true)), vec![])
    );
}

#[test]
fn an_error_reply_refuses_the_request_by_its_name() {
    let (mut rig, _) = dex_with_settings();
    rig.expect(call_error(1, SMART_SHIFT, 1, &[1], 0x02));
    assert_eq!(
        rig.write(DEX, "scroll-ratchet", json!(1)),
        (
            Err(DriverError::Rejected("invalid argument".into())),
            vec![]
        )
    );
}

#[test]
fn a_device_the_receiver_cant_reach_is_offline() {
    let (mut rig, _) = dex_with_settings();
    rig.expect(unreachable(1, SMART_SHIFT, 1, &[1]));
    assert_eq!(
        rig.write(DEX, "scroll-ratchet", json!(1)),
        (
            Err(DriverError::Offline),
            vec![SessionEvent::Offline { key: DEX.into() }]
        )
    );
}

#[test]
fn a_timeout_refuses_the_request_and_checks_the_device_again() {
    let (mut rig, _) = dex_with_settings();
    rig.silent(call(1, SMART_SHIFT, 0, &[], &[]));
    // The check: a root request, as the device has no battery.
    rig.silent(call(1, 0x00, 0, &[0x00, 0x01], &[]));
    assert_eq!(
        rig.read(DEX, "scroll-ratchet"),
        (
            Err(DriverError::Rejected("the device didn't answer".into())),
            vec![SessionEvent::Offline { key: DEX.into() }]
        )
    );

    // Still there, after a timeout: online all along.
    let (mut rig, _) = dex_with_settings();
    rig.silent(call(1, SMART_SHIFT, 0, &[], &[]));
    rig.expect(call(1, 0x00, 0, &[0x00, 0x01], &[1, 0, 0]));
    assert_eq!(
        rig.read(DEX, "scroll-ratchet"),
        (
            Err(DriverError::Rejected("the device didn't answer".into())),
            vec![]
        )
    );
}

#[test]
fn a_setting_the_device_wont_read_is_left_out_of_online() {
    let mut rig = dex_paired();
    rig.input(&link(1, DEX_WPID, true));
    rig.expect(ping(1, 1, 4, 2));
    discovery(&mut rig, 1, &SCROLL_MODEL);
    rig.expect(call_error(1, SMART_SHIFT, 0, &[], 0x02));
    rig.expect(call(1, SMART_SHIFT, 0, &[], &[2, 10]));
    let events = rig.done();
    assert_eq!(
        events[1],
        SessionEvent::Online {
            key: DEX.into(),
            values: values(&[("smart-shift", json!(10))]),
        }
    );
}

/// The DEX with enhanced smart shift (0x2111), whose torque setting asks
/// the device as it's built.
const TORQUE_MODEL: Model = Model {
    features: &[(0x0001, 0, 2), (0x0005, 0, 0), (0x2111, 0, 0)],
    name: "PRO X 2 DEX",
    kind: 3,
};

#[test]
fn a_logitech_error_while_building_settings_leaves_discovery_to_redo() {
    let mut rig = dex_paired();
    rig.input(&link(1, DEX_WPID, true));
    rig.expect(ping(1, 1, 4, 2));
    discovery(&mut rig, 1, &TORQUE_MODEL);
    rig.expect(call_error(1, 3, 0, &[], 0x05));
    assert_eq!(rig.done(), []);

    // Back: discovered again from the root, and this time no torque.
    rig.input(&link(1, DEX_WPID, true));
    discovery(&mut rig, 1, &TORQUE_MODEL);
    rig.expect(call(1, 3, 0, &[], &[0x00]));
    rig.expect(call(1, 3, 1, &[], &[2, 10, 50]));
    rig.expect(call(1, 3, 1, &[], &[2, 10, 50]));
    let events = rig.done();
    let ids: Vec<&str> = described(&events)
        .settings
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(ids, ["scroll-ratchet", "smart-shift"]);
    assert!(matches!(events[1], SessionEvent::Online { .. }));
}

const PERFORMANCE_MX: u16 = 0x101A;
const PERFORMANCE_MX_KEY: &str = "performance-mouse-mx";

/// The Performance Mouse MX, HID++ 1.0, online: its descriptor names three
/// register settings.
fn performance_mx_online() -> (Rig, DeviceDesc) {
    let mut rig = Rig::new(LIGHTSPEED);
    lightspeed_start(&mut rig, &[(PERFORMANCE_MX, None)]);
    rig.start();
    rig.input(&link(1, PERFORMANCE_MX, true));
    rig.expect(reg_at(1, 0x80, 0x00, &[0x10, 0x02, 0x04], &[]));
    rig.expect(reg_at(1, 0x81, 0x00, &[], &[0x10, 0x02, 0x04]));
    rig.expect(reg_at(1, 0x81, 0x07, &[], &[0x07, 0x00]));
    rig.expect(reg_at(1, 0x81, 0x63, &[], &[0x84]));
    rig.expect(reg_at(1, 0x81, 0x01, &[], &[0x42]));
    rig.expect(reg_at(1, 0x81, 0x01, &[], &[0x42]));
    let events = rig.done();
    assert_eq!(events.len(), 3, "{events:?}");
    let desc = described(&events).clone();
    assert_eq!(
        events[1],
        SessionEvent::Online {
            key: PERFORMANCE_MX_KEY.into(),
            values: values(&[
                ("dpi-old", json!(0x84)),
                ("smooth-scroll", json!(true)),
                ("side-scroll", json!(true)),
            ]),
        }
    );
    assert!(matches!(events[2], SessionEvent::Battery { .. }));
    (rig, desc)
}

#[test]
fn a_hidpp10_device_gets_the_register_settings_its_descriptor_names() {
    let (_, desc) = performance_mx_online();
    let ids: Vec<&str> = desc.settings.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["dpi-old", "smooth-scroll", "side-scroll"]);
    let dpi = setting(&desc, "dpi-old");
    assert_eq!(dpi.role.as_deref(), Some("dpi"));
    assert_eq!(dpi.group, Group::Performance);
    assert_eq!(dpi.choices.len(), 15);
    assert_eq!(dpi.choices[3], Choice(json!(0x84), "400".into()));
}

#[test]
fn a_register_write_keeps_the_register_s_other_bits() {
    let (mut rig, _) = performance_mx_online();
    rig.expect(reg_at(1, 0x81, 0x01, &[], &[0x42]));
    rig.expect(reg_at(1, 0x80, 0x01, &[0x02], &[]));
    rig.expect(reg_at(1, 0x81, 0x01, &[], &[0x02]));
    assert_eq!(
        rig.write(PERFORMANCE_MX_KEY, "smooth-scroll", json!(false)),
        (Ok(json!(false)), vec![])
    );
}

// The session: onboard profiles lock DPI and report rate

/// The DEX with what it really has for performance: onboard profiles,
/// the extended report rate and the extended DPI.
const DEX_PERFORMANCE_MODEL: Model = Model {
    features: &[
        (0x0001, 0, 2),
        (0x0005, 0, 0),
        (0x8100, 0, 0),
        (0x8061, 0, 0),
        (0x2202, 0, 0),
    ],
    name: "PRO X 2 DEX",
    kind: 3,
};
const ONBOARD: u8 = 3;
const RATE: u8 = 4;
const DPI: u8 = 5;

/// The DEX's DPI list for one direction: 400, 800 and 1600.
fn dex_dpi_list(direction: u8) -> Exchange {
    call(
        1,
        DPI,
        2,
        &[0x00, direction, 0x00],
        &[0, 0, 0, 0x01, 0x90, 0x03, 0x20, 0x06, 0x40],
    )
}

#[test]
fn onboard_profiles_lock_dpi_and_report_rate_and_come_first() {
    let mut rig = dex_paired();
    rig.input(&link(1, DEX_WPID, true));
    rig.expect(ping(1, 1, 4, 2));
    discovery(&mut rig, 1, &DEX_PERFORMANCE_MODEL);
    // Two profiles, then the end.
    rig.expect(call(
        1,
        ONBOARD,
        5,
        &[0, 0, 0, 0],
        &[0x00, 0x01, 0x01, 0x00],
    ));
    rig.expect(call(
        1,
        ONBOARD,
        5,
        &[0, 0, 0, 4],
        &[0x00, 0x02, 0x01, 0x00],
    ));
    rig.expect(call(1, ONBOARD, 5, &[0, 0, 0, 8], &[0xFF, 0xFF]));
    // 125 Hz to 8000 Hz.
    rig.expect(call(1, RATE, 1, &[], &[0x00, 0x7F]));
    // X, Y and lift-off.
    rig.expect(call(1, DPI, 1, &[0x00], &[0x00, 0x00, 0x03]));
    rig.expect(dex_dpi_list(0));
    rig.expect(dex_dpi_list(1));
    // Onboard, profile 1; 2000 Hz on the wireless link; 800 by 800,
    // lift-off high.
    rig.expect(call(1, ONBOARD, 2, &[], &[0x01]));
    rig.expect(call(1, ONBOARD, 4, &[], &[0x00, 0x01]));
    rig.expect(call(1, RATE, 2, &[0x01], &[0x04]));
    rig.expect(call(
        1,
        DPI,
        5,
        &[],
        &[0x00, 0x03, 0x20, 0x03, 0x20, 0x03, 0x20, 0x03, 0x20, 0x02],
    ));
    let events = rig.done();
    let desc = described(&events);
    let ids: Vec<&str> = desc.settings.iter().map(|s| s.id.as_str()).collect();
    // The core re-applies in this order: onboard profiles before what it locks.
    assert_eq!(
        ids,
        ["onboard_profiles", "report_rate_extended", "dpi_extended"]
    );
    for id in ["report_rate_extended", "dpi_extended"] {
        let spec = setting(desc, id);
        assert_eq!(spec.locked_by.as_deref(), Some("onboard_profiles"), "{id}");
        assert_eq!(spec.unlocked_values, [json!(0)], "{id}");
        assert_eq!(spec.group, Group::Performance, "{id}");
    }
    assert_eq!(setting(desc, "onboard_profiles").locked_by, None);
    assert_eq!(
        setting(desc, "report_rate_extended").role.as_deref(),
        Some("polling_rate")
    );
    assert_eq!(setting(desc, "dpi_extended").role.as_deref(), Some("dpi"));
    assert_eq!(
        setting(desc, "onboard_profiles").role.as_deref(),
        Some("onboard_profiles")
    );
    assert_eq!(
        events[1],
        SessionEvent::Online {
            key: DEX.into(),
            values: values(&[
                ("onboard_profiles", json!(1)),
                ("report_rate_extended", json!(2000)),
                ("dpi_extended", json!([[0, 800], [1, 800], [2, 2]])),
            ]),
        }
    );
}

// The session: changes made on the device

fn changed(setting: &str, value: Value) -> SessionEvent {
    SessionEvent::SettingChanged {
        key: DEX.into(),
        setting: setting.into(),
        value,
    }
}

/// The DEX's link coming up, with `model`'s features: ping, then discovery.
fn dex_with(model: &Model) -> Rig {
    let mut rig = dex_paired();
    rig.input(&link(1, DEX_WPID, true));
    rig.expect(ping(1, 1, 4, 2));
    discovery(&mut rig, 1, model);
    rig
}

/// Hands over everything, and checks the device came online.
fn comes_online(rig: &mut Rig) {
    let events = rig.done();
    assert!(
        matches!(events.last(), Some(SessionEvent::Online { .. })),
        "{events:?}"
    );
}

/// A ratchet (0x2110) and a hi-res wheel (0x2121), whose notifications
/// report the ratchet.
const WHEEL_MODEL: Model = Model {
    features: &[
        (0x0001, 0, 2),
        (0x0005, 0, 0),
        (0x2110, 0, 0),
        (0x2121, 0, 0),
    ],
    name: "PRO X 2 DEX",
    kind: 3,
};
/// Smart shift is at [`SMART_SHIFT`], as in [`SCROLL_MODEL`].
const HIRES_WHEEL: u8 = 4;

/// The wheel online, ratcheted, scrolling down at low resolution.
fn wheel_online() -> Rig {
    let mut rig = dex_with(&WHEEL_MODEL);
    // The wheel's direction and resolution, the ratchet and SmartShift.
    rig.expect(call(1, HIRES_WHEEL, 1, &[], &[0x00]));
    rig.expect(call(1, HIRES_WHEEL, 1, &[], &[0x00]));
    rig.expect(call(1, SMART_SHIFT, 0, &[], &[0x02, 0x10]));
    rig.expect(call(1, SMART_SHIFT, 0, &[], &[0x02, 0x10]));
    comes_online(&mut rig);
    rig
}

fn ratchet_event(ratchet: u8) -> Vec<u8> {
    long(1, &[HIRES_WHEEL, 0x10, ratchet])
}

#[test]
fn a_ratchet_change_on_the_device_is_reported() {
    let mut rig = wheel_online();
    rig.input(&ratchet_event(0));
    assert_eq!(rig.done(), [changed("scroll-ratchet", json!(1))]);
    rig.input(&ratchet_event(1));
    assert_eq!(rig.done(), [changed("scroll-ratchet", json!(2))]);
    // An unusual value, which Solaar skips.
    rig.input(&ratchet_event(2));
    assert_eq!(rig.done(), []);
}

#[test]
fn a_change_to_a_setting_the_device_lacks_is_not_reported() {
    // A hi-res wheel with no ratchet setting.
    const FREE_WHEEL_MODEL: Model = Model {
        features: &[(0x0001, 0, 2), (0x0005, 0, 0), (0x2121, 0, 0)],
        name: "PRO X 2 DEX",
        kind: 3,
    };
    const FREE_WHEEL: u8 = 3;
    let mut rig = dex_with(&FREE_WHEEL_MODEL);
    rig.expect(call(1, FREE_WHEEL, 1, &[], &[0x00]));
    rig.expect(call(1, FREE_WHEEL, 1, &[], &[0x00]));
    comes_online(&mut rig);
    rig.input(&long(1, &[FREE_WHEEL, 0x10, 0x01]));
    assert_eq!(rig.done(), []);
}

#[test]
fn a_change_from_an_offline_device_brings_it_online() {
    let mut rig = wheel_online();
    rig.input(&link(1, DEX_WPID, false));
    rig.expect(reg(0x80, 0x03, &[0xFF], &[]));
    assert_eq!(rig.done(), [SessionEvent::Offline { key: DEX.into() }]);
    // The ratchet changes, which the online sequence reads.
    rig.input(&ratchet_event(0));
    rig.expect(call(1, 0x00, 0, &[0x00, 0x01], &[1, 0, 0]));
    rig.expect(call(1, HIRES_WHEEL, 1, &[], &[0x00]));
    rig.expect(call(1, HIRES_WHEEL, 1, &[], &[0x00]));
    rig.expect(call(1, SMART_SHIFT, 0, &[], &[0x01, 0x10]));
    rig.expect(call(1, SMART_SHIFT, 0, &[], &[0x01, 0x10]));
    let events = rig.done();
    let [SessionEvent::Online { values, .. }] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!(values["scroll-ratchet"], json!(1));
}

/// Onboard profiles (0x8100), at [`ONBOARD`].
const PROFILES_MODEL: Model = Model {
    features: &[(0x0001, 0, 2), (0x0005, 0, 0), (0x8100, 0, 0)],
    name: "PRO X 2 DEX",
    kind: 3,
};

#[test]
fn a_profile_switch_on_the_device_is_reported_alone() {
    let mut rig = dex_with(&PROFILES_MODEL);
    // Profiles 1 and 2, both enabled.
    rig.expect(call(
        1,
        ONBOARD,
        5,
        &[0, 0, 0, 0],
        &[0x00, 0x01, 0x01, 0x00],
    ));
    rig.expect(call(
        1,
        ONBOARD,
        5,
        &[0, 0, 0, 4],
        &[0x00, 0x02, 0x01, 0x00],
    ));
    rig.expect(call(1, ONBOARD, 5, &[0, 0, 0, 8], &[0xFF, 0xFF]));
    // Onboard, on profile 1.
    rig.expect(call(1, ONBOARD, 2, &[], &[0x01]));
    rig.expect(call(1, ONBOARD, 4, &[], &[0x00, 0x01]));
    comes_online(&mut rig);
    rig.input(&long(1, &[ONBOARD, 0x00, 0x00, 0x02]));
    assert_eq!(rig.done(), [changed("onboard_profiles", json!(2))]);
    // A profile the setting doesn't offer.
    rig.input(&long(1, &[ONBOARD, 0x00, 0x00, 0x05]));
    assert_eq!(rig.done(), []);
    // The DPI button: Solaar reads the profile for its DPI; Famulus asks
    // nothing, and reports nothing.
    rig.input(&long(1, &[ONBOARD, 0x10, 0x01]));
    assert_eq!(rig.done(), []);
}

#[test]
fn a_backlight_level_change_on_the_device_is_reported() {
    // A keyboard backlight with levels (0x1982 version 3).
    const BACKLIGHT_MODEL: Model = Model {
        features: &[(0x0001, 0, 2), (0x0005, 0, 0), (0x1982, 0, 3)],
        name: "PRO X 2 DEX",
        kind: 0,
    };
    const BACKLIGHT: u8 = 3;
    // On, in manual mode, at level 2, fading after 30 s each way.
    let state = [
        0x01, 0x18, 0x20, 0x00, 0x00, 0x02, 0x06, 0x00, 0x06, 0x00, 0x06, 0x00,
    ];
    let mut rig = dex_with(&BACKLIGHT_MODEL);
    rig.expect(call(1, BACKLIGHT, 0, &[], &state));
    // Four levels.
    rig.expect(call(1, BACKLIGHT, 2, &[], &[0x04]));
    for _ in 0..5 {
        rig.expect(call(1, BACKLIGHT, 0, &[], &state));
    }
    comes_online(&mut rig);
    rig.input(&long(1, &[BACKLIGHT, 0x00, 0x01, 0x03]));
    assert_eq!(rig.done(), [changed("backlight_level", json!(3))]);
    // Past the last level.
    rig.input(&long(1, &[BACKLIGHT, 0x00, 0x01, 0x07]));
    assert_eq!(rig.done(), []);
}

#[test]
fn a_probe_names_the_features_that_gave_no_settings() {
    // Onboard profiles and smart shift; no root, name or firmware is named.
    const PROBED_MODEL: Model = Model {
        features: &[
            (0x0001, 0, 2),
            (0x0005, 0, 0),
            (0x8100, 0, 0),
            (0x2110, 0, 0),
        ],
        name: "PRO X 2 DEX",
        kind: 3,
    };
    const SHIFT: u8 = 4;
    let mut rig = dex_with(&PROBED_MODEL);
    // One profile, disabled: no onboard profiles setting.
    rig.expect(call(
        1,
        ONBOARD,
        5,
        &[0, 0, 0, 0],
        &[0x00, 0x01, 0x00, 0x00],
    ));
    rig.expect(call(1, ONBOARD, 5, &[0, 0, 0, 4], &[0xFF, 0xFF]));
    rig.expect(call(1, SHIFT, 0, &[], &[0x02, 0x10]));
    rig.expect(call(1, SHIFT, 0, &[], &[0x02, 0x10]));
    comes_online(&mut rig);
    let probe = rig.probe(DEX);
    assert_eq!(probe["settings"], json!(["scroll-ratchet", "smart-shift"]));
    assert_eq!(probe["features_without_settings"], json!(["8100"]));
}

#[test]
fn haptic_play_is_never_reapplied_and_the_haptic_level_is() {
    // Haptics (0x19B0).
    const HAPTIC_MODEL: Model = Model {
        features: &[(0x0001, 0, 2), (0x0005, 0, 0), (0x19B0, 0, 0)],
        name: "PRO X 2 DEX",
        kind: 3,
    };
    const HAPTIC: u8 = 3;
    let mut rig = dex_with(&HAPTIC_MODEL);
    // On, at a level of 50 out of Solaar's five; and two waveforms.
    rig.expect(call(1, HAPTIC, 1, &[], &[0x01, 50, 0x01]));
    rig.expect(call(1, HAPTIC, 0, &[], &[0, 0, 0, 0, 0, 0, 0, 0x03]));
    rig.expect(call(1, HAPTIC, 1, &[], &[0x01, 50, 0x01]));
    let events = rig.done();
    let desc = described(&events);
    let play = setting(desc, "haptic-play");
    assert_eq!(play.persistence, Persistence::Volatile);
    assert!(!play.readable);
    assert_eq!(setting(desc, "haptic-level").persistence, Persistence::Host);
}

#[test]
fn the_dex_over_its_cable_has_the_key_it_has_behind_its_receiver() {
    // Over its cable, in a model of its own: its settings aren't the point.
    const CABLE_MODEL: Model = Model {
        features: &[(0x0001, 0, 2), (0x0005, 0, 0)],
        name: "PRO X 2 DEX",
        kind: 3,
    };
    let mut rig = Rig::new((0xC0A0, 2));
    // Famulus's entry gives no protocol: a ping.
    rig.expect(ping(hidpp::DIRECT, 1, 4, 2));
    discovery(&mut rig, hidpp::DIRECT, &CABLE_MODEL);
    let events = rig.start();
    let desc = appeared(&events)[0];
    // The key the receiver gives it, so the core makes one device with two
    // connections.
    assert_eq!(desc.key, DEX);
    assert_eq!(desc.kind, DeviceKind::Mouse);
    assert_eq!(desc.connection, Some(Connection::Wired));
    assert_eq!(desc.support, SupportLevel::Verified);
    assert_eq!(detail(desc, "USB ID"), Some("046d:c0a0"));
    assert_eq!(events.last(), Some(&online(DEX)), "{events:?}");
}

#[test]
fn a_device_on_its_cable_reads_its_wired_report_rate() {
    // A mouse from Solaar's wired ranges, with the extended report rate.
    const WIRED_MODEL: Model = Model {
        features: &[(0x0001, 0, 2), (0x0005, 0, 0), (0x8061, 0, 0)],
        name: "G Wired Mouse",
        kind: 3,
    };
    const WIRED_RATE: u8 = 3;
    let mut rig = Rig::new((0xC07F, 2));
    rig.expect(ping(hidpp::DIRECT, 1, 4, 2));
    discovery(&mut rig, hidpp::DIRECT, &WIRED_MODEL);
    rig.expect(call(hidpp::DIRECT, WIRED_RATE, 1, &[], &[0x00, 0x7F]));
    // The wired connection's rate: 1000 Hz.
    rig.expect(call(hidpp::DIRECT, WIRED_RATE, 2, &[0x00], &[0x03]));
    let events = rig.start();
    let Some(SessionEvent::Online { values, .. }) = events.last() else {
        panic!("{events:?}");
    };
    assert_eq!(values["report_rate_extended"], json!(1000));
}
