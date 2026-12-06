// SPDX-License-Identifier: GPL-3.0-or-later
//! The SteelSeries engine's sessions, over a scripted interface and a clock
//! the tests move (m1-steelseries criterion 5).

use famulus_devicedb::{Connection, families};
use famulus_drivers::clock::Clock;
use famulus_drivers::steelseries::{
    BUSY_FOR, BUSY_RETRY, POLL, SAVE_AFTER, SPACING, STEELSERIES, WAIT, codec,
};
use famulus_drivers::{Cx, DeviceDesc, Driver, DriverError, Session, SessionEvent};
use famulus_hid::testing::FakeTransport;
use famulus_hid::{ReportType, Transport, TransportError};
use famulus_model::{
    Battery, BatteryState, DeviceKind, HidInterface, Kind, Persistence, SupportLevel,
};
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A mouse's product id and interface number (the vendor is always 1038).
type At = (u16, i32);

const AEROX9_WIRED: At = (0x185A, 3);
const AEROX9_DONGLE: At = (0x1858, 3);
const AEROX9_WOW_DONGLE: At = (0x1874, 3);
const AEROX9: &str = "aerox-9-wireless";
const RIVAL3_WIRELESS: At = (0x1830, 3);
const RIVAL100: At = (0x1702, 0);
const RIVAL700: At = (0x1700, 0);
const KINZU_V2: At = (0x1366, 0);

const WIRED_BATTERY: &[u8] = &[0x00, 0x92];
const DONGLE_BATTERY: &[u8] = &[0x00, 0xD2];
const WIRED_SAVE: &[u8] = &[0x00, 0x11, 0x00];
const DONGLE_SAVE: &[u8] = &[0x00, 0x51, 0x00];
const FIRMWARE: &[u8] = &[0x00, 0x10, 0x00];
/// Polling rate 1000 Hz over each connection.
const WIRED_RATE: &[u8] = &[0x00, 0x2B, 0x00];
const DONGLE_RATE: &[u8] = &[0x00, 0x6B, 0x00];
/// rivalcfg's battery_v1: bit 7 is charging, the rest (level / 5) + 1.
const SEVENTY: &[u8] = &[0xD2, 0x0F];
/// The dongle's answer to every command while it's busy: on the Aerox 9,
/// for about 1.3 s after a polling-rate change (measured at step 13).
const BUSY: &[u8] = &[0x40, 0xFF, 0x01];

fn interface((product, number): At) -> HidInterface {
    HidInterface {
        id: format!("1038:{product:04x}:{number}"),
        vendor_id: 0x1038,
        product_id: product,
        interface_number: number,
        usage_page: 0xFFC0,
        usage: 0x0001,
        manufacturer: "SteelSeries".into(),
        product: "a mouse".into(),
    }
}

/// A clock that moves only when told to, or when a session sleeps.
#[derive(Clone)]
struct FakeClock(Arc<Mutex<Instant>>);

impl FakeClock {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }

    fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }

    fn set(&self, to: Instant) {
        *self.0.lock().unwrap() = to;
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

/// A scripted interface that notes, by the fake clock, when each report went
/// out and how long each read was allowed to wait.
struct Timed {
    script: FakeTransport,
    clock: FakeClock,
    sent: Vec<(Instant, ReportType, Vec<u8>)>,
    waits: Vec<Duration>,
}

impl Transport for Timed {
    fn write(&mut self, report: &[u8]) -> Result<(), TransportError> {
        let now = self.clock.now();
        self.sent.push((now, ReportType::Output, report.to_vec()));
        self.script.write(report)
    }

    fn write_feature(&mut self, report: &[u8]) -> Result<(), TransportError> {
        let now = self.clock.now();
        self.sent.push((now, ReportType::Feature, report.to_vec()));
        self.script.write_feature(report)
    }

    fn read(&mut self, deadline: Instant) -> Result<Vec<u8>, TransportError> {
        let now = self.clock.now();
        self.waits.push(deadline.saturating_duration_since(now));
        self.script.read(deadline)
    }
}

struct Rig {
    session: Box<dyn Session>,
    key: String,
    io: Timed,
    clock: FakeClock,
    events: Vec<SessionEvent>,
}

impl Rig {
    fn new(at: At) -> Self {
        let clock = FakeClock::new();
        let session = STEELSERIES.start_with(&interface(at), Box::new(clock.clone()));
        let key = famulus_devicedb::find(0x1038, at.0, at.1)
            .expect("a mouse in the definitions")
            .model
            .key
            .to_string();
        Self {
            session,
            key,
            io: Timed {
                script: FakeTransport::new(),
                clock: clock.clone(),
                sent: Vec::new(),
                waits: Vec::new(),
            },
            clock,
            events: Vec::new(),
        }
    }

    /// A started rig whose start-up traffic and events are cleared.
    fn started(at: At, start_up: &[(&[u8], &[&[u8]])]) -> Self {
        let mut rig = Self::new(at);
        for (out, replies) in start_up {
            rig.expect(out, replies);
        }
        rig.start();
        rig.io.sent.clear();
        rig.io.waits.clear();
        rig
    }

    /// Expects the output report `out` next, answered with `replies`.
    fn expect(&mut self, out: &[u8], replies: &[&[u8]]) {
        let script = std::mem::take(&mut self.io.script);
        self.io.script = script.expect(out, replies);
    }

    fn expect_feature(&mut self, out: &[u8], replies: &[&[u8]]) {
        let script = std::mem::take(&mut self.io.script);
        self.io.script = script.expect_feature(out, replies);
    }

    fn with<T>(&mut self, f: impl FnOnce(&mut dyn Session, &mut Cx) -> T) -> T {
        let mut unmatched = VecDeque::new();
        let mut cx = Cx::new(&mut self.io, &mut self.events, &mut unmatched);
        f(self.session.as_mut(), &mut cx)
    }

    fn start(&mut self) -> Vec<SessionEvent> {
        self.with(|session, cx| session.start(cx));
        self.done()
    }

    fn write(&mut self, setting: &str, value: Value) -> Result<Value, DriverError> {
        let key = self.key.clone();
        let result = self.with(|session, cx| session.write(cx, &key, setting, &value));
        self.io.script.assert_done();
        result
    }

    fn timer(&mut self) -> Vec<SessionEvent> {
        self.with(|session, cx| session.timer(cx));
        self.done()
    }

    fn check(&mut self) -> Vec<SessionEvent> {
        let key = self.key.clone();
        self.with(|session, cx| session.check(cx, &key));
        self.done()
    }

    fn stop(&mut self) {
        self.with(|session, cx| session.stop(cx));
        self.io.script.assert_done();
    }

    fn probe(&mut self) -> Value {
        let key = self.key.clone();
        let report = self.with(|session, cx| session.probe(cx, &key));
        self.io.script.assert_done();
        report
    }

    /// Checks the script ran to its end, and hands over the events.
    fn done(&mut self) -> Vec<SessionEvent> {
        self.io.script.assert_done();
        std::mem::take(&mut self.events)
    }

    /// Moves the clock to the session's next timer and runs it.
    fn run_timer(&mut self) -> Vec<SessionEvent> {
        let due = self.session.next_timer().expect("a timer");
        self.clock.set(due);
        self.timer()
    }

    /// The times between consecutive reports sent so far.
    fn gaps(&self) -> Vec<Duration> {
        self.io
            .sent
            .windows(2)
            .map(|pair| pair[1].0 - pair[0].0)
            .collect()
    }
}

fn appeared(events: &[SessionEvent]) -> DeviceDesc {
    match events.first() {
        Some(SessionEvent::Appeared(desc)) => desc.clone(),
        other => panic!("the first event should be Appeared, not {other:?}"),
    }
}

fn online(key: &str) -> SessionEvent {
    SessionEvent::Online {
        key: key.into(),
        values: Map::new(),
    }
}

fn offline(key: &str) -> SessionEvent {
    SessionEvent::Offline { key: key.into() }
}

fn battery(key: &str, level: Option<u8>, state: BatteryState) -> SessionEvent {
    SessionEvent::Battery {
        key: key.into(),
        battery: level.map(|level| Battery {
            level: Some(level),
            state,
            voltage_mv: None,
        }),
    }
}

fn detail<'a>(desc: &'a DeviceDesc, label: &str) -> Option<&'a str> {
    desc.details
        .iter()
        .find(|(l, _)| l == label)
        .map(|(_, v)| v.as_str())
}

// Claims

#[test]
fn it_claims_only_interfaces_in_the_definitions() {
    assert_eq!(STEELSERIES.name(), "steelseries");
    assert!(STEELSERIES.claims(&interface(AEROX9_DONGLE)));
    assert!(STEELSERIES.claims(&interface(AEROX9_WIRED)));
    assert!(STEELSERIES.claims(&interface(RIVAL100)));
    // The Aerox 9's other interfaces, a product rivalcfg doesn't know, and
    // another vendor's mouse with a SteelSeries product id.
    assert!(!STEELSERIES.claims(&interface((0x1858, 0))));
    assert!(!STEELSERIES.claims(&interface((0x1858, 4))));
    assert!(!STEELSERIES.claims(&interface((0xFFFF, 3))));
    let mut logitech = interface(AEROX9_DONGLE);
    logitech.vendor_id = 0x046D;
    assert!(!STEELSERIES.claims(&logitech));
}

#[test]
fn real_hardware_gets_the_steelseries_and_logitech_drivers() {
    let names: Vec<&str> = famulus_drivers::all().iter().map(|d| d.name()).collect();
    assert_eq!(names, ["steelseries", "logitech"]);
}

// What a session reports

#[test]
fn a_mouse_appears_as_its_model_over_its_connection() {
    let mut rig = Rig::new(AEROX9_DONGLE);
    rig.expect(DONGLE_BATTERY, &[SEVENTY]);
    let desc = appeared(&rig.start());
    assert_eq!(desc.key, AEROX9);
    assert_eq!(desc.name, "SteelSeries Aerox 9 Wireless");
    assert_eq!(desc.kind, DeviceKind::Mouse);
    assert_eq!(desc.support, SupportLevel::Verified);
    assert_eq!(desc.via, None);
    assert_eq!(desc.connection, Some(Connection::Wireless));
    assert_eq!(detail(&desc, "Connection"), Some("2.4 GHz"));
    assert_eq!(detail(&desc, "USB ID"), Some("1038:1858"));
    let family = families()
        .iter()
        .find(|f| f.file == "steelseries/aerox9_wireless.toml")
        .unwrap();
    let specs: Vec<_> = family.settings.iter().map(|s| s.spec()).collect();
    assert_eq!(desc.settings, specs);
    assert!(desc.settings.iter().all(|s| !s.readable));
    assert!(
        desc.settings
            .iter()
            .all(|s| s.persistence == Persistence::Flash || s.kind == Kind::Action)
    );
}

#[test]
fn a_model_sharing_a_family_appears_as_itself() {
    let mut rig = Rig::new(AEROX9_WOW_DONGLE);
    rig.expect(DONGLE_BATTERY, &[SEVENTY]);
    let desc = appeared(&rig.start());
    assert_eq!(desc.key, "aerox-9-wireless-wow-edition");
    assert_eq!(desc.support, SupportLevel::Reported);
    assert_eq!(detail(&desc, "USB ID"), Some("1038:1874"));
}

// Online state

#[test]
fn a_mouse_that_answers_its_battery_read_comes_online() {
    let mut rig = Rig::new(AEROX9_DONGLE);
    rig.expect(DONGLE_BATTERY, &[SEVENTY]);
    let events = rig.start();
    assert_eq!(
        events[1..],
        [
            online(AEROX9),
            battery(AEROX9, Some(70), BatteryState::Discharging)
        ]
    );
    assert_eq!(rig.io.waits, [WAIT], "the battery read waits 200 ms");
}

#[test]
fn a_sleeping_mouse_appears_offline() {
    let mut rig = Rig::new(AEROX9_DONGLE);
    rig.expect(DONGLE_BATTERY, &[]);
    let events = rig.start();
    assert_eq!(events.len(), 1, "only Appeared: {events:?}");
}

#[test]
fn a_wired_only_mouse_is_online_once_open_with_nothing_sent() {
    let mut rig = Rig::new(KINZU_V2);
    let events = rig.start();
    assert_eq!(appeared(&events).connection, Some(Connection::Wired));
    assert_eq!(events[1..], [online("kinzu-v2")]);
    assert!(rig.io.sent.is_empty());
    assert_eq!(rig.session.next_timer(), None, "nothing to poll");
}

#[test]
fn the_battery_is_read_again_every_60_seconds() {
    let mut rig = Rig::new(AEROX9_DONGLE);
    rig.expect(DONGLE_BATTERY, &[SEVENTY]);
    rig.start();
    let started = rig.clock.now();
    assert_eq!(rig.session.next_timer(), Some(started + POLL));

    // Unchanged: nothing to report.
    rig.expect(DONGLE_BATTERY, &[SEVENTY]);
    assert_eq!(rig.run_timer(), []);
    // Asleep.
    rig.expect(DONGLE_BATTERY, &[]);
    assert_eq!(rig.run_timer(), [offline(AEROX9)]);
    // Awake, and lower.
    rig.expect(DONGLE_BATTERY, &[&[0xD2, 0x0B]]);
    assert_eq!(
        rig.run_timer(),
        [
            online(AEROX9),
            battery(AEROX9, Some(50), BatteryState::Discharging)
        ]
    );
    assert_eq!(rig.clock.now(), started + 3 * POLL);
}

#[test]
fn a_sleeping_mouse_is_read_once_more_before_a_refusal() {
    let mut rig = Rig::new(AEROX9_DONGLE);
    rig.expect(DONGLE_BATTERY, &[]);
    rig.start();
    // Still asleep.
    rig.expect(DONGLE_BATTERY, &[]);
    assert_eq!(rig.check(), []);
    // Moved, so awake.
    rig.expect(DONGLE_BATTERY, &[SEVENTY]);
    assert_eq!(
        rig.check(),
        [
            online(AEROX9),
            battery(AEROX9, Some(70), BatteryState::Discharging)
        ]
    );
    // Online already: nothing to read.
    assert_eq!(rig.check(), []);
}

// Battery codecs

#[test]
fn battery_v1_levels_and_charging() {
    let cases: &[(&[u8], Option<u8>, BatteryState)] = &[
        (&[0x92, 0x0F], Some(70), BatteryState::Discharging),
        (&[0x92, 0x8F], Some(70), BatteryState::Charging),
        (&[0x92, 0x95], Some(100), BatteryState::Full),
        (&[0x92, 0x15], Some(100), BatteryState::Discharging),
        (&[0x92, 0x01], Some(0), BatteryState::Discharging),
        // (0 - 1) * 5 and (22 - 1) * 5: out of range, so unknown.
        (&[0x92, 0x00], None, BatteryState::Unknown),
        (&[0x92, 0x16], None, BatteryState::Unknown),
        // Too short to hold a level.
        (&[0x92], None, BatteryState::Unknown),
    ];
    for (reply, level, state) in cases {
        let mut rig = Rig::new(AEROX9_WIRED);
        rig.expect(WIRED_BATTERY, &[reply]);
        let events = rig.start();
        let expected = match level {
            Some(_) => vec![online(AEROX9), battery(AEROX9, *level, *state)],
            None => Vec::new(),
        };
        assert_eq!(events[1..], expected, "{reply:02x?}");
    }
}

#[test]
fn battery_v2_levels_and_charging() {
    let key = "rival-3-wireless";
    let cases: &[(&[u8], Option<u8>, BatteryState)] = &[
        (&[64, 0, 0], Some(64), BatteryState::Discharging),
        (&[64, 0, 1], Some(64), BatteryState::Charging),
        (&[100, 0, 1], Some(100), BatteryState::Full),
        (&[101, 0, 0], None, BatteryState::Unknown),
    ];
    for (reply, level, state) in cases {
        let mut rig = Rig::new(RIVAL3_WIRELESS);
        rig.expect(&[0x00, 0xAA, 0x01], &[reply]);
        let events = rig.start();
        let expected = match level {
            Some(_) => vec![online(key), battery(key, *level, *state)],
            None => Vec::new(),
        };
        assert_eq!(events[1..], expected, "{reply:?}");
    }
}

// Firmware

#[test]
fn firmware_is_read_when_online_and_shown_as_a_detail() {
    let mut rig = Rig::new(RIVAL100);
    rig.expect(FIRMWARE, &[&[0x01, 0x21, 0x00, 0x00]]);
    let events = rig.start();
    let desc = appeared(&events);
    assert_eq!(detail(&desc, "Firmware"), Some("1.33"));
    assert_eq!(events[1..], [online("rival-100")]);
}

#[test]
fn firmware_that_doesnt_answer_is_left_out() {
    let mut rig = Rig::new(RIVAL100);
    rig.expect(FIRMWARE, &[]);
    let events = rig.start();
    assert_eq!(detail(&appeared(&events), "Firmware"), None);
    assert_eq!(events[1..], [online("rival-100")]);
}

// Writes

#[test]
fn commands_are_at_least_50_ms_apart() {
    let mut rig = Rig::new(AEROX9_WIRED);
    rig.expect(WIRED_BATTERY, &[SEVENTY]);
    rig.start();
    rig.expect(WIRED_RATE, &[]);
    rig.write("polling_rate", json!(1000)).unwrap();
    rig.expect(&[0x00, 0x21, 0x01, 0x00, 0x12, 0xAB, 0x34], &[]);
    rig.write("z1_color", json!("#12ab34")).unwrap();
    assert_eq!(rig.gaps(), [SPACING, SPACING]);

    // Long after the last command, the next goes at once.
    rig.clock.advance(Duration::from_secs(1));
    let asked = rig.clock.now();
    rig.expect(WIRED_RATE, &[]);
    rig.write("polling_rate", json!(1000)).unwrap();
    assert_eq!(rig.io.sent.last().unwrap().0, asked);
}

#[test]
fn a_wired_write_needs_no_readback() {
    let mut rig = Rig::started(AEROX9_WIRED, &[(WIRED_BATTERY, &[SEVENTY])]);
    rig.expect(WIRED_RATE, &[]);
    assert_eq!(rig.write("polling_rate", json!(1000)), Ok(json!(1000)));
    assert!(rig.io.waits.is_empty(), "no read: {:?}", rig.io.waits);
}

#[test]
fn a_write_over_2_4_ghz_waits_for_its_readback() {
    let mut rig = Rig::started(AEROX9_DONGLE, &[(DONGLE_BATTERY, &[SEVENTY])]);
    rig.expect(DONGLE_RATE, &[&[0x6B, 0x00]]);
    assert_eq!(rig.write("polling_rate", json!(1000)), Ok(json!(1000)));
    assert_eq!(rig.io.waits, [WAIT]);
    assert_eq!(rig.done(), []);
}

#[test]
fn a_write_with_no_readback_is_rejected_and_the_mouse_read_again() {
    let mut rig = Rig::started(AEROX9_DONGLE, &[(DONGLE_BATTERY, &[SEVENTY])]);
    // Fell asleep since the last poll.
    rig.expect(DONGLE_RATE, &[]);
    rig.expect(DONGLE_BATTERY, &[]);
    assert!(matches!(
        rig.write("polling_rate", json!(1000)),
        Err(DriverError::Rejected(_))
    ));
    assert_eq!(rig.done(), [offline(AEROX9)]);

    // Awake, but the readback went missing: still online.
    rig.expect(DONGLE_BATTERY, &[SEVENTY]);
    rig.check();
    rig.expect(DONGLE_RATE, &[]);
    rig.expect(DONGLE_BATTERY, &[SEVENTY]);
    assert!(matches!(
        rig.write("polling_rate", json!(1000)),
        Err(DriverError::Rejected(_))
    ));
    assert_eq!(rig.done(), []);
}

// The dongle's answers

/// How many times a command goes out while the dongle stays busy.
fn tries() -> usize {
    (BUSY_FOR.as_millis() / BUSY_RETRY.as_millis()) as usize + 1
}

/// Scripts `out` answered busy `times` times, then with `answer`.
fn busy_then(rig: &mut Rig, out: &[u8], times: usize, answer: &[&[u8]]) {
    for _ in 0..times {
        rig.expect(out, &[BUSY]);
    }
    rig.expect(out, answer);
}

#[test]
fn a_late_answer_to_another_command_is_skipped() {
    let mut rig = Rig::started(AEROX9_DONGLE, &[(DONGLE_BATTERY, &[SEVENTY])]);
    // The last save's answer, come late, then the write's own.
    rig.expect(DONGLE_RATE, &[&[0x51, 0x00, 0x01], &[0x6B, 0x00, 0x01]]);
    assert_eq!(rig.write("polling_rate", json!(1000)), Ok(json!(1000)));
    assert_eq!(rig.io.sent.len(), 1, "sent once");

    // A battery read skips a late answer too.
    rig.expect(DONGLE_SAVE, &[&[0x51, 0x00, 0x01]]);
    rig.expect(DONGLE_BATTERY, &[&[0x6B, 0x00, 0x01], &[0xD2, 0x0B]]);
    rig.clock.advance(POLL);
    assert_eq!(
        rig.timer(),
        [battery(AEROX9, Some(50), BatteryState::Discharging)]
    );
}

#[test]
fn a_busy_write_is_resent_every_100_ms_until_the_dongle_takes_it() {
    let mut rig = Rig::started(AEROX9_DONGLE, &[(DONGLE_BATTERY, &[SEVENTY])]);
    busy_then(&mut rig, DONGLE_RATE, 12, &[&[0x6B, 0x00, 0x01]]);
    assert_eq!(rig.write("polling_rate", json!(1000)), Ok(json!(1000)));
    assert_eq!(rig.gaps(), vec![BUSY_RETRY; 12]);
    let taken = rig.io.sent.last().unwrap().0;
    assert_eq!(
        rig.session.next_timer(),
        Some(taken + SAVE_AFTER),
        "saved 2 s after the dongle took it"
    );
    assert_eq!(rig.done(), []);
}

#[test]
fn a_write_still_busy_after_3_seconds_is_refused_and_not_saved() {
    let mut rig = Rig::started(AEROX9_DONGLE, &[(DONGLE_BATTERY, &[SEVENTY])]);
    let poll = rig.session.next_timer().unwrap();
    for _ in 0..tries() {
        rig.expect(DONGLE_RATE, &[BUSY]);
    }
    match rig.write("polling_rate", json!(1000)) {
        Err(DriverError::Rejected(why)) => assert!(why.contains("didn't answer"), "{why}"),
        other => panic!("refused, not {other:?}"),
    }
    let sent = &rig.io.sent;
    assert_eq!(sent.last().unwrap().0 - sent[0].0, BUSY_FOR);
    assert_eq!(
        BUSY_FOR,
        Duration::from_secs(3),
        "the Aerox 9's dongle was busy for up to 1.8 s"
    );
    assert_eq!(rig.session.next_timer(), Some(poll), "no save");
    assert_eq!(rig.done(), [offline(AEROX9)], "switched off, most likely");
}

#[test]
fn a_battery_read_answered_40_ff_briefly_is_resent() {
    let mut rig = Rig::started(AEROX9_DONGLE, &[(DONGLE_BATTERY, &[SEVENTY])]);
    busy_then(&mut rig, DONGLE_BATTERY, 5, &[SEVENTY]);
    assert_eq!(rig.run_timer(), [], "still online, at 70%");
}

#[test]
fn forty_ff_for_3_seconds_means_the_mouse_is_off_and_then_one_is_enough() {
    let mut rig = Rig::started(AEROX9_DONGLE, &[(DONGLE_BATTERY, &[SEVENTY])]);
    for _ in 0..tries() {
        rig.expect(DONGLE_BATTERY, &[BUSY]);
    }
    assert_eq!(rig.run_timer(), [offline(AEROX9)]);
    // Offline, a single 40 ff answer says it's still off.
    rig.io.sent.clear();
    rig.expect(DONGLE_BATTERY, &[BUSY]);
    assert_eq!(rig.check(), []);
    assert_eq!(rig.io.sent.len(), 1);
    // Switched on again.
    rig.expect(DONGLE_BATTERY, &[SEVENTY]);
    assert_eq!(
        rig.check(),
        [
            online(AEROX9),
            battery(AEROX9, Some(70), BatteryState::Discharging)
        ]
    );
}

#[test]
fn a_mouse_switched_off_at_start_up_is_read_once() {
    let mut rig = Rig::new(AEROX9_DONGLE);
    rig.expect(DONGLE_BATTERY, &[BUSY]);
    let events = rig.start();
    assert_eq!(events[1..], [], "offline");
    assert_eq!(rig.io.sent.len(), 1);
}

#[test]
fn a_busy_save_is_resent() {
    let mut rig = Rig::started(AEROX9_DONGLE, &[(DONGLE_BATTERY, &[SEVENTY])]);
    rig.expect(DONGLE_RATE, &[&[0x6B, 0x00, 0x01]]);
    rig.write("polling_rate", json!(1000)).unwrap();
    rig.io.waits.clear();
    busy_then(&mut rig, DONGLE_SAVE, 3, &[&[0x51, 0x00, 0x01]]);
    assert_eq!(rig.run_timer(), []);
    assert_eq!(rig.io.sent.len(), 5, "the write, then the save four times");
    assert_eq!(rig.io.waits, [WAIT; 4], "each waited for its answer");
}

#[test]
fn only_a_connection_with_a_readback_has_a_busy_answer() {
    // Over the cable, 40 ff is just a battery answer with no level in it.
    let mut rig = Rig::new(AEROX9_WIRED);
    rig.expect(WIRED_BATTERY, &[BUSY]);
    let events = rig.start();
    assert_eq!(events[1..], [], "offline, read once");
}

#[test]
fn feature_report_settings_go_out_as_feature_reports() {
    let mut rig = Rig::started(RIVAL700, &[(FIRMWARE, &[&[0x01, 0x21]])]);
    let def = families()
        .iter()
        .find(|f| f.file == "steelseries/rival700.toml")
        .and_then(|f| f.settings.iter().find(|s| s.id == "logo_color"))
        .unwrap();
    let value = json!("#ff0000");
    let (report, bytes) = codec::encode(def, Connection::Wired, &value).unwrap();
    assert_eq!(report, ReportType::Feature);
    rig.expect_feature(&bytes, &[]);
    assert_eq!(rig.write("logo_color", value.clone()), Ok(value));
    assert_eq!(rig.io.sent[0].1, ReportType::Feature);
}

#[test]
fn an_rgbgradientv2_too_short_is_refused_with_nothing_sent() {
    let mut rig = Rig::started(RIVAL700, &[(FIRMWARE, &[&[0x01, 0x21]])]);
    // Two stops, and the closing one rivalcfg adds: at least 99 ms.
    let value = json!({"duration": 90, "stops": [[0, "#ff0000"], [50, "#0000ff"]]});
    assert!(matches!(
        rig.write("logo_color", value),
        Err(DriverError::Invalid(_))
    ));
    assert!(rig.io.sent.is_empty());
    assert_eq!(rig.session.next_timer(), None, "no save for a refusal");
}

// Saving to flash

#[test]
fn one_save_goes_out_2_seconds_after_the_last_accepted_write() {
    let mut rig = Rig::started(AEROX9_WIRED, &[(WIRED_BATTERY, &[SEVENTY])]);
    let poll = rig.session.next_timer().unwrap();
    rig.expect(WIRED_RATE, &[]);
    rig.write("polling_rate", json!(1000)).unwrap();
    rig.clock.advance(Duration::from_secs(1));
    rig.expect(WIRED_RATE, &[]);
    rig.write("polling_rate", json!(1000)).unwrap();
    let last = rig.io.sent.last().unwrap().0;
    assert_eq!(rig.session.next_timer(), Some(last + SAVE_AFTER));

    // Not yet.
    rig.clock.set(last + SAVE_AFTER - Duration::from_millis(1));
    assert_eq!(rig.timer(), []);
    // Now, once.
    rig.expect(WIRED_SAVE, &[]);
    assert_eq!(rig.run_timer(), []);
    assert_eq!(
        rig.session.next_timer(),
        Some(poll),
        "only the poll is left"
    );
    rig.clock.advance(SAVE_AFTER);
    rig.timer();
}

#[test]
fn the_save_over_2_4_ghz_is_the_dongles() {
    let mut rig = Rig::started(AEROX9_DONGLE, &[(DONGLE_BATTERY, &[SEVENTY])]);
    rig.expect(DONGLE_RATE, &[&[0x6B, 0x00]]);
    rig.write("polling_rate", json!(1000)).unwrap();
    rig.expect(DONGLE_SAVE, &[]);
    rig.run_timer();
}

#[test]
fn no_write_means_no_save() {
    let mut rig = Rig::started(AEROX9_WIRED, &[(WIRED_BATTERY, &[SEVENTY])]);
    rig.clock.advance(SAVE_AFTER * 10);
    assert_eq!(rig.timer(), []);
    let mut rig = Rig::started(KINZU_V2, &[]);
    assert_eq!(rig.session.next_timer(), None);
    rig.stop();
}

#[test]
fn a_rejected_write_schedules_no_save() {
    let mut rig = Rig::started(AEROX9_DONGLE, &[(DONGLE_BATTERY, &[SEVENTY])]);
    let poll = rig.session.next_timer().unwrap();
    rig.expect(DONGLE_RATE, &[]);
    rig.expect(DONGLE_BATTERY, &[SEVENTY]);
    assert!(rig.write("polling_rate", json!(1000)).is_err());
    assert!(rig.session.next_timer().unwrap() >= poll);
    rig.stop();
}

#[test]
fn a_pending_save_goes_out_on_stop() {
    let mut rig = Rig::started(AEROX9_WIRED, &[(WIRED_BATTERY, &[SEVENTY])]);
    rig.expect(WIRED_RATE, &[]);
    rig.write("polling_rate", json!(1000)).unwrap();
    rig.expect(WIRED_SAVE, &[]);
    rig.stop();
    assert!(rig.gaps().iter().all(|gap| *gap >= SPACING));
    // And not again later.
    rig.clock.advance(SAVE_AFTER);
    rig.timer();
}

// Probe

#[test]
fn a_probe_reads_the_connection_again_and_reports_it() {
    let mut rig = Rig::started(AEROX9_DONGLE, &[(DONGLE_BATTERY, &[SEVENTY])]);
    rig.expect(DONGLE_BATTERY, &[&[0xD2, 0x0E, 0x00]]);
    let report = rig.probe();
    assert_eq!(report["model"], AEROX9);
    assert_eq!(report["support"], "verified");
    assert_eq!(report["definition"], "steelseries/aerox9_wireless.toml");
    let sources = report["sources"].as_array().unwrap();
    assert_eq!(
        sources,
        &[
            json!("devices/aerox9_wireless_wired.py"),
            json!("devices/aerox9_wireless_wireless.py")
        ]
    );
    assert_eq!(report["connection"], "2.4 GHz");
    assert_eq!(report["usb"], "1038:1858");
    assert_eq!(report["interface"], 3);
    assert_eq!(report["battery"], "d20e00");
    assert_eq!(report["firmware"], Value::Null);
    // What the read found is reported as an event, as any read's is.
    assert_eq!(
        rig.done(),
        [battery(AEROX9, Some(65), BatteryState::Discharging)]
    );
}

#[test]
fn a_probe_of_a_sleeping_mouse_says_so() {
    let mut rig = Rig::started(AEROX9_DONGLE, &[(DONGLE_BATTERY, &[])]);
    rig.expect(DONGLE_BATTERY, &[]);
    let report = rig.probe();
    assert_eq!(report["battery"], Value::Null);
    assert_eq!(report["online"], false);
}

#[test]
fn a_probe_reads_the_firmware_again() {
    let mut rig = Rig::started(RIVAL100, &[(FIRMWARE, &[&[0x01, 0x21]])]);
    rig.expect(FIRMWARE, &[&[0x01, 0x22]]);
    let report = rig.probe();
    assert_eq!(report["firmware"], "0122");
    assert_eq!(report["battery"], Value::Null);
    assert_eq!(report["online"], true);
}
