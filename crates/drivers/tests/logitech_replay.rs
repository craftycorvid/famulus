// SPDX-License-Identifier: GPL-3.0-or-later
//! The Logitech driver against traffic recorded from the reference PRO X 2 DEX
//! and PRO X headset with `famulusd --record` (m1-logitech criterion 11). Each
//! recording must be sent exactly as recorded, and is answered as recorded.
//!
//! A recording holds everything the interface delivered, including replies to
//! other programs' requests (Solaar's, the kernel's own HID++ driver's) and
//! notifications. Each test makes the calls the daemon made, in its order: the
//! re-applied values after a device comes online, and the reads and writes of
//! the `famulusctl` commands run during the session. The serial numbers and the
//! unit ID are zeroed, as are the four bytes after each DEX firmware entry's
//! product ID.

use famulus_drivers::clock::Clock;
use famulus_drivers::logitech::LOGITECH;
use famulus_drivers::{Cx, Driver, DriverError, Session, SessionEvent};
use famulus_hid::testing::ReplayTransport;
use famulus_hid::{Transport, TransportError};
use famulus_model::HidInterface;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DEX: &str = "pro-x-2-dex";
const HEADSET: &str = "pro-x-wireless-gaming-headset";
/// No events.
const NOTHING: [&str; 0] = [];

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

/// A recording played back, each read moving the clock 4 ms. A
/// request the recording doesn't have next fails the test there and then: a
/// session would take the error as a device that didn't answer, and carry on.
struct Played {
    recording: ReplayTransport,
    clock: FakeClock,
}

impl Transport for Played {
    fn write(&mut self, report: &[u8]) -> Result<(), TransportError> {
        self.recording.write(report).map_err(|e| panic!("{e}"))
    }

    fn write_feature(&mut self, report: &[u8]) -> Result<(), TransportError> {
        self.recording
            .write_feature(report)
            .map_err(|e| panic!("{e}"))
    }

    fn read(&mut self, deadline: Instant) -> Result<Vec<u8>, TransportError> {
        self.clock.clone().sleep(Duration::from_millis(4));
        self.recording.read(deadline)
    }
}

struct Replay {
    session: Box<dyn Session>,
    io: Played,
    clock: FakeClock,
    /// Reports an exchange passed over, for [`Session::report`] next, as the
    /// daemon's runtime keeps them.
    unmatched: VecDeque<Vec<u8>>,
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
        // On Windows the driver claims nothing yet; its sessions still play.
        assert_eq!(
            LOGITECH.claims(&interface),
            cfg!(not(windows)),
            "{interface:?}"
        );
        let clock = FakeClock(Arc::new(Mutex::new(Instant::now())));
        Self {
            session: LOGITECH.start_with(&interface, Box::new(clock.clone())),
            io: Played {
                recording: ReplayTransport::parse(&text).unwrap(),
                clock: clock.clone(),
            },
            clock,
            unmatched: VecDeque::new(),
        }
    }

    fn with<T>(&mut self, f: impl FnOnce(&mut dyn Session, &mut Cx) -> T) -> (T, Vec<String>) {
        let mut events = Vec::new();
        let out = f(
            self.session.as_mut(),
            &mut Cx::new(&mut self.io, &mut events, &mut self.unmatched),
        );
        (out, brief(&events))
    }

    fn start(&mut self) -> Vec<String> {
        self.with(|session, cx| session.start(cx)).1
    }

    fn read(&mut self, key: &str, setting: &str) -> Result<Value, DriverError> {
        let (value, events) = self.with(|session, cx| session.read(cx, key, setting));
        assert_eq!(events, NOTHING, "reading {setting}");
        value
    }

    fn write(&mut self, key: &str, setting: &str, value: Value) -> Result<Value, DriverError> {
        let (value, events) = self.with(|session, cx| session.write(cx, key, setting, &value));
        assert_eq!(events, NOTHING, "writing {setting}");
        value
    }

    /// The re-applied values: each written and read back as it was.
    fn reapply(&mut self, key: &str, values: &[(&str, Value)]) {
        for (setting, value) in values {
            assert_eq!(
                self.write(key, setting, value.clone()),
                Ok(value.clone()),
                "{setting}"
            );
        }
    }

    /// Hands the session the reports its last call passed over, one at a time,
    /// as the runtime does after each call.
    fn settle(&mut self) -> Vec<String> {
        let mut events = Vec::new();
        while let Some(report) = self.unmatched.pop_front() {
            events.extend(self.with(|session, cx| session.report(cx, &report)).1);
        }
        events
    }

    /// The next recorded report nobody asked for. What its exchanges pass
    /// over waits for [`Replay::settle`], as the runtime first re-applies
    /// values to a device that comes online.
    fn next_report(&mut self) -> Vec<String> {
        let report = self
            .io
            .recording
            .read(self.clock.now())
            .expect("a recorded report before the next request");
        self.with(|session, cx| session.report(cx, &report)).1
    }

    /// Every recorded report up to the recording's next request, or its end,
    /// each followed by what it passed over. Only for a stretch where no
    /// device comes online: the reports run on past where the runtime would
    /// re-apply values.
    fn drain(&mut self) -> Vec<String> {
        let mut events = Vec::new();
        while let Ok(report) = self.io.recording.read(self.clock.now()) {
            events.extend(self.with(|session, cx| session.report(cx, &report)).1);
            events.extend(self.settle());
        }
        events
    }

    /// Moves the clock to the session's next timer and runs it, then hands
    /// over what it passed over.
    fn run_timer(&mut self) -> Vec<String> {
        let due = self.session.next_timer().expect("a timer");
        *self.clock.0.lock().unwrap() = due;
        let mut events = self.with(|session, cx| session.timer(cx)).1;
        events.extend(self.settle());
        events
    }

    fn finish(&self) {
        self.io.recording.finish().unwrap();
    }
}

/// Events as short lines: what a test asserts.
fn brief(events: &[SessionEvent]) -> Vec<String> {
    events
        .iter()
        .map(|event| match event {
            SessionEvent::Appeared(desc) => format!("appeared {}", desc.key),
            SessionEvent::Described(desc) => format!("described {}", desc.key),
            SessionEvent::Gone { key } => format!("gone {key}"),
            SessionEvent::Online { key, values } => {
                format!("online {key} {}", Value::Object(values.clone()))
            }
            SessionEvent::Offline { key } => format!("offline {key}"),
            SessionEvent::Battery { key, battery } => match battery {
                Some(battery) => format!("battery {key} {}", battery.summary()),
                None => format!("battery {key} none"),
            },
            SessionEvent::SettingChanged {
                key,
                setting,
                value,
            } => format!("changed {key} {setting} = {value}"),
        })
        .collect()
}

fn dpi(x: u32, y: u32) -> Value {
    json!([[0, x], [1, y], [2, 2]])
}

#[test]
fn the_dex_over_its_cable_reads_its_wired_rate_and_takes_the_stored_values() {
    let mut replay = Replay::new("logitech-dex-cable.jsonl");
    // Onboard mode, Profile 1: 1000 Hz on the cable, 800 DPI.
    let online = json!({
        "onboard_profiles": 1,
        "report_rate_extended": 1000,
        "dpi_extended": dpi(800, 800),
    });
    assert_eq!(
        replay.start(),
        [
            format!("appeared {DEX}"),
            format!("described {DEX}"),
            format!("online {DEX} {online}"),
            format!("battery {DEX} 81% charging"),
        ]
    );
    // The values stored from its 2.4 GHz connection, re-applied.
    replay.reapply(
        DEX,
        &[
            ("onboard_profiles", json!(0)),
            ("report_rate_extended", json!(500)),
            ("dpi_extended", dpi(1200, 1200)),
        ],
    );
    assert_eq!(replay.settle(), NOTHING);
    assert_eq!(replay.read(DEX, "report_rate_extended"), Ok(json!(500)));
    assert_eq!(replay.read(DEX, "onboard_profiles"), Ok(json!(0)));
    // Charging, reported by the mouse every minute or two, up to full.
    let events = replay.drain();
    assert_eq!(
        events.first().map(String::as_str),
        Some("battery pro-x-2-dex 82% charging")
    );
    assert_eq!(
        events.last().map(String::as_str),
        Some("battery pro-x-2-dex 100% full")
    );
    replay.finish();
}

#[test]
fn the_dex_behind_its_receiver_through_wake_ups_writes_and_power_cycles() {
    let mut replay = Replay::new("logitech-dex-receiver.jsonl");
    // Paired, asleep: the receiver's start finds it, its link down.
    assert_eq!(replay.start(), [format!("appeared {DEX}")]);
    // The kernel's HID++ driver had asked too: its link-down notifications
    // come again, and each marks the receiver's configuration pending.
    assert_eq!(replay.settle(), NOTHING);

    // Moved: its link comes up, and it's discovered and read, in onboard
    // mode with Profile 1's 8000 Hz and 800 DPI.
    let onboard = json!({
        "dpi_extended": dpi(800, 800),
        "onboard_profiles": 1,
        "report_rate_extended": 8000,
    });
    assert_eq!(
        replay.next_report(),
        [
            format!("described {DEX}"),
            format!("online {DEX} {onboard}"),
            format!("battery {DEX} 75%"),
        ]
    );
    // The values stored from the first run.
    replay.reapply(
        DEX,
        &[
            ("onboard_profiles", json!(0)),
            ("report_rate_extended", json!(1000)),
            ("dpi_extended", dpi(1600, 1600)),
        ],
    );
    // What came while it was read: the kernel driver's pings answered, the
    // DEX's own DPI, report rate and battery broadcasts, and two 0x1D4B
    // reconnections, after each of which it's read again.
    let host = |dpi: Value, rate: u32| json!({"dpi_extended": dpi, "onboard_profiles": 0, "report_rate_extended": rate});
    let again = format!("online {DEX} {}", host(dpi(1600, 1600), 1000));
    assert_eq!(replay.settle(), [again.clone(), again]);

    // `famulusctl get` three times, then a report rate and a DPI set.
    assert_eq!(replay.read(DEX, "onboard_profiles"), Ok(json!(0)));
    assert_eq!(replay.read(DEX, "dpi_extended"), Ok(dpi(1600, 1600)));
    assert_eq!(replay.read(DEX, "report_rate_extended"), Ok(json!(1000)));
    assert_eq!(
        replay.write(DEX, "report_rate_extended", json!(500)),
        Ok(json!(500))
    );
    assert_eq!(replay.settle(), NOTHING);
    assert_eq!(replay.read(DEX, "report_rate_extended"), Ok(json!(500)));
    assert_eq!(
        replay.write(DEX, "dpi_extended", dpi(1200, 1200)),
        Ok(dpi(1200, 1200))
    );
    assert_eq!(replay.settle(), NOTHING);
    assert_eq!(replay.read(DEX, "dpi_extended"), Ok(dpi(1200, 1200)));

    // Switched off: the receiver says its link is down; nothing was polled.
    assert_eq!(replay.next_report(), [format!("offline {DEX}")]);
    assert_eq!(replay.settle(), NOTHING);
    // On again, back in onboard mode, as it forgets host mode.
    let woken = |battery: &str| {
        [
            format!("online {DEX} {onboard}"),
            format!("battery {DEX} {battery}"),
        ]
    };
    let stored = [
        ("onboard_profiles", json!(0)),
        ("report_rate_extended", json!(500)),
        ("dpi_extended", dpi(1200, 1200)),
    ];
    let again = format!("online {DEX} {}", host(dpi(1200, 1200), 500));
    assert_eq!(replay.next_report(), woken("74%"));
    replay.reapply(DEX, &stored);
    assert_eq!(replay.settle(), [again.clone(), again.clone()]);
    // Its battery broadcast, unchanged.
    assert_eq!(replay.next_report(), NOTHING);
    // A second drop 2.5 s later, and back 35 s after that.
    assert_eq!(replay.next_report(), [format!("offline {DEX}")]);
    assert_eq!(replay.settle(), NOTHING);
    assert_eq!(replay.next_report(), woken("74%"));
    replay.reapply(DEX, &stored);
    assert_eq!(replay.settle(), [again.clone(), again]);
    assert_eq!(replay.next_report(), NOTHING);
    // Asleep.
    assert_eq!(replay.next_report(), [format!("offline {DEX}")]);
    assert_eq!(replay.settle(), NOTHING);
    // `solaar show`: the receiver's replies to Solaar's requests, which
    // carry no software ID, and the link-down notification its request for
    // connections brought, which marks the configuration pending again.
    assert_eq!(replay.drain(), NOTHING);
    replay.finish();
}

#[test]
fn the_headset_on_its_own_dongle_reads_auto_off_from_the_root_and_goes_off() {
    let mut replay = Replay::new("logitech-headset.jsonl");
    // Its feature set reports no versions, so each comes from the root: its
    // 0x1F20 is version 4, with auto-off.
    let values = json!({
        "adc_power_management": 30,
        "equalizer": [[0, 3], [1, 0], [2, 0], [3, 0], [4, 0], [5, -2], [6, 0], [7, 0], [8, 0], [9, 4]],
        "sidetone": 40,
    });
    assert_eq!(
        replay.start(),
        [
            format!("appeared {HEADSET}"),
            format!("described {HEADSET}"),
            format!("online {HEADSET} {values}"),
            format!("battery {HEADSET} 73%"),
        ]
    );
    assert_eq!(replay.settle(), NOTHING);
    assert_eq!(
        replay.write(HEADSET, "adc_power_management", json!(45)),
        Ok(json!(45))
    );
    assert_eq!(replay.read(HEADSET, "adc_power_management"), Ok(json!(45)));
    // 51 minutes of polls; the voltage wanders, so most are reported.
    let mut batteries = Vec::new();
    for _ in 0..51 {
        batteries.extend(replay.run_timer());
    }
    assert_eq!(
        batteries.first().map(String::as_str),
        Some("battery pro-x-wireless-gaming-headset 76%")
    );
    assert_eq!(
        batteries.last().map(String::as_str),
        Some("battery pro-x-wireless-gaming-headset 75%")
    );
    assert!(
        batteries.iter().all(|b| b.starts_with("battery ")),
        "{batteries:?}"
    );
    // Switched off: its last ADC event has no measurement.
    assert_eq!(replay.next_report(), [format!("offline {HEADSET}")]);
    assert_eq!(replay.drain(), NOTHING);
    // The dongle answers each poll for it with an error: still off.
    for _ in 0..3 {
        assert_eq!(replay.run_timer(), NOTHING);
    }
    replay.finish();
}

#[test]
fn a_headset_off_at_start_is_found_by_the_next_poll() {
    let mut replay = Replay::new("logitech-headset-off-at-start.jsonl");
    // The dongle answers discovery for it, but not a setting's read.
    assert_eq!(replay.start(), [format!("appeared {HEADSET}")]);
    assert_eq!(replay.settle(), NOTHING);
    // Switched on: its ADC event can't be read before its features are
    // known again, so it waits for the poll.
    assert_eq!(replay.drain(), NOTHING);
    let values = json!({
        "adc_power_management": 45,
        "equalizer": [[0, 3], [1, 0], [2, 0], [3, 0], [4, 0], [5, -2], [6, 0], [7, 0], [8, 0], [9, 4]],
        "sidetone": 40,
    });
    assert_eq!(
        replay.run_timer(),
        [
            format!("described {HEADSET}"),
            format!("online {HEADSET} {values}"),
            format!("battery {HEADSET} 77%"),
        ]
    );
    for _ in 0..46 {
        let events = replay.run_timer();
        assert!(
            events.iter().all(|e| e.starts_with("battery ")),
            "{events:?}"
        );
    }
    // The values from before the session put back.
    let flat = json!([
        [0, 0],
        [1, 0],
        [2, 0],
        [3, 0],
        [4, 0],
        [5, 0],
        [6, 0],
        [7, 0],
        [8, 0],
        [9, 0]
    ]);
    assert_eq!(replay.write(HEADSET, "sidetone", json!(60)), Ok(json!(60)));
    assert_eq!(replay.write(HEADSET, "equalizer", flat.clone()), Ok(flat));
    assert_eq!(
        replay.write(HEADSET, "adc_power_management", json!(30)),
        Ok(json!(30))
    );
    replay.finish();
}
