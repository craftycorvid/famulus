// SPDX-License-Identifier: GPL-3.0-or-later
//! The SteelSeries engine against traffic recorded from the reference Aerox 9
//! Wireless with `famulusd --record` (m1-steelseries criterion 11). Each
//! recording must be sent exactly as recorded, and is answered as recorded.

use famulus_drivers::clock::Clock;
use famulus_drivers::steelseries::STEELSERIES;
use famulus_drivers::{Cx, Driver, DriverError, Session, SessionEvent};
use famulus_hid::testing::ReplayTransport;
use famulus_hid::{Transport, TransportError};
use famulus_model::{BatteryState, HidInterface};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const AEROX9: &str = "aerox-9-wireless";

/// A clock that moves only when a session sleeps or a test says so.
#[derive(Clone)]
struct FakeClock(Arc<Mutex<Instant>>);

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }

    fn sleep(&mut self, duration: Duration) {
        *self.0.lock().unwrap() += duration;
    }
}

/// A recording played back, each answer taking the 2 ms the Aerox 9's
/// answers took, so the engine's 3 s of resends to a busy dongle come to as
/// many reads as they did on the mouse.
struct Played {
    recording: ReplayTransport,
    clock: FakeClock,
}

impl Played {
    fn finish(&self) -> Result<(), String> {
        self.recording.finish()
    }
}

impl Transport for Played {
    fn write(&mut self, report: &[u8]) -> Result<(), TransportError> {
        self.recording.write(report)
    }

    fn write_feature(&mut self, report: &[u8]) -> Result<(), TransportError> {
        self.recording.write_feature(report)
    }

    fn read(&mut self, deadline: Instant) -> Result<Vec<u8>, TransportError> {
        self.clock.clone().sleep(Duration::from_millis(2));
        self.recording.read(deadline)
    }
}

struct Replay {
    session: Box<dyn Session>,
    io: Played,
    clock: FakeClock,
    events: Vec<SessionEvent>,
}

impl Replay {
    /// A session for the interface the recording's header names.
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/recordings")
            .join(name);
        let text = std::fs::read_to_string(&path).expect("the recording");
        let header: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        let interface: HidInterface = serde_json::from_value(header["interface"].clone()).unwrap();
        assert!(STEELSERIES.claims(&interface), "{interface:?}");
        let clock = FakeClock(Arc::new(Mutex::new(Instant::now())));
        Self {
            session: STEELSERIES.start_with(&interface, Box::new(clock.clone())),
            io: Played {
                recording: ReplayTransport::parse(&text).unwrap(),
                clock: clock.clone(),
            },
            clock,
            events: Vec::new(),
        }
    }

    fn with<T>(&mut self, f: impl FnOnce(&mut dyn Session, &mut Cx) -> T) -> T {
        let mut unmatched = VecDeque::new();
        let mut cx = Cx::new(&mut self.io, &mut self.events, &mut unmatched);
        f(self.session.as_mut(), &mut cx)
    }

    fn events(&mut self) -> Vec<SessionEvent> {
        std::mem::take(&mut self.events)
    }

    fn start(&mut self) -> Vec<SessionEvent> {
        self.with(|session, cx| session.start(cx));
        self.events()
    }

    fn write(&mut self, setting: &str, value: Value) -> Result<Value, DriverError> {
        self.with(|session, cx| session.write(cx, AEROX9, setting, &value))
    }

    fn check(&mut self) -> Vec<SessionEvent> {
        self.with(|session, cx| session.check(cx, AEROX9));
        self.events()
    }

    fn probe(&mut self) -> (Value, Vec<SessionEvent>) {
        let report = self.with(|session, cx| session.probe(cx, AEROX9));
        (report, self.events())
    }

    /// Moves the clock to the session's next timer and runs it.
    fn run_timer(&mut self) -> Vec<SessionEvent> {
        let due = self.session.next_timer().expect("a timer");
        *self.clock.0.lock().unwrap() = due;
        self.with(|session, cx| session.timer(cx));
        self.events()
    }
}

#[test]
fn over_the_dongle_a_write_after_a_rate_change_is_resent_until_taken() {
    let mut replay = Replay::new("aerox9-dongle-busy.jsonl");
    let events = replay.start();
    assert!(
        matches!(&events[..], [
            SessionEvent::Appeared(desc),
            SessionEvent::Online { .. },
            SessionEvent::Battery { battery: Some(b), .. },
        ] if desc.key == AEROX9 && b.level == Some(50) && b.state == BatteryState::Discharging),
        "{events:?}"
    );

    // The battery the probe's read found each time, as recorded.
    for (rate, busy, level) in [(500, 17, 55), (1000, 11, 50)] {
        assert_eq!(replay.write("polling_rate", json!(rate)), Ok(json!(rate)));
        // The dongle answers 40 ff for over a second, then takes it.
        assert_eq!(
            replay.write("z1_color", json!("#ff8000")),
            Ok(json!("#ff8000")),
            "after {busy} busy answers"
        );
        let (report, events) = replay.probe();
        assert_eq!(report["online"], json!(true));
        assert!(
            matches!(&events[..], [SessionEvent::Battery { battery: Some(b), .. }] if b.level == Some(level)),
            "{events:?}"
        );
        // The save, 2 s after the colour was taken.
        assert_eq!(replay.run_timer(), []);
    }
    replay.io.finish().unwrap();
}

#[test]
fn over_the_cable_writes_wait_for_nothing_and_the_save_follows() {
    let mut replay = Replay::new("aerox9-wired.jsonl");
    let events = replay.start();
    assert!(
        matches!(&events[..], [
            SessionEvent::Appeared(desc),
            SessionEvent::Online { .. },
            SessionEvent::Battery { battery: Some(b), .. },
        ] if desc.key == AEROX9 && b.level == Some(55) && b.state == BatteryState::Charging),
        "{events:?}"
    );
    // A minute apart, charging to 60%. The mouse also sent 60% twice
    // unasked, which changes nothing.
    assert_eq!(replay.run_timer(), []);
    let events = replay.run_timer();
    assert!(
        matches!(&events[..], [SessionEvent::Battery { battery: Some(b), .. }] if b.level == Some(60)),
        "{events:?}"
    );
    assert_eq!(replay.run_timer(), []);

    // Putting back the values from before step 13.
    for (setting, value) in [
        ("sensitivity", json!([800])),
        ("z1_color", json!("#ff0000")),
        ("sleep_timer", json!(5)),
    ] {
        assert_eq!(replay.write(setting, value.clone()), Ok(value));
    }
    // The save, 2 s after the last.
    assert_eq!(replay.run_timer(), []);
    replay.io.finish().unwrap();
}

#[test]
fn switched_off_over_the_dongle_it_goes_offline_and_comes_back_by_itself() {
    let mut replay = Replay::new("aerox9-dongle-off.jsonl");
    let events = replay.start();
    assert!(
        matches!(&events[..], [_, SessionEvent::Online { .. }, SessionEvent::Battery { battery: Some(b), .. }] if b.level == Some(40)),
        "{events:?}"
    );
    // Switched off: the next poll is answered 40 ff for 3 s, 30 reads.
    let events = replay.run_timer();
    assert!(
        matches!(&events[..], [SessionEvent::Offline { key }] if key == AEROX9),
        "{events:?}"
    );
    // A write was refused as offline after one more read.
    assert_eq!(replay.check(), []);
    // Two polls a minute apart, one read each, still off.
    assert_eq!(replay.run_timer(), []);
    assert_eq!(replay.run_timer(), []);
    // Switched on again: the next poll finds it.
    let events = replay.run_timer();
    assert!(
        matches!(&events[..], [SessionEvent::Online { .. }, SessionEvent::Battery { battery: Some(b), .. }] if b.level == Some(40)),
        "{events:?}"
    );
    replay.io.finish().unwrap();
}
