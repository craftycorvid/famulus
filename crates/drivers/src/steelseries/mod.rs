// SPDX-License-Identifier: GPL-3.0-or-later
//! SteelSeries mice, driven from the definitions in `famulus-devicedb`.
//!
//! One session per claimed interface, holding one device: the model behind
//! that USB ID, over that connection. Every setting is write-only and kept in
//! the mouse's flash, which a save command writes 2 s after the last accepted
//! write (docs/specs/2026-12-05-m1-steelseries.md, "The engine").
//!
//! The battery codecs are ported from the `battery_level` functions in
//! rivalcfg 4.17.0's `rivalcfg/devices/*.py`, by Fabien Loison and
//! contributors, under the WTFPL; the firmware version is formatted as
//! `Mouse.firmware_version` in `rivalcfg/mouse.py` does.

pub mod codec;
pub mod import;

use crate::clock::{Clock, SystemClock};
use crate::{Cx, DeviceDesc, Driver, DriverError, Session, SessionEvent};
use famulus_devicedb::{
    BatteryCodec, ConnectionDef, Family, Model, Request, SettingDef, UsbId, find,
};
use famulus_hid::{ReportType, TransportError, to_hex};
use famulus_model::{Battery, BatteryState, DeviceKind, HidInterface};
use serde_json::{Map, Value, json};
use std::time::{Duration, Instant};

/// The least time between two commands to one interface: rivalcfg's delay.
/// Some mice, such as the Kinzu v2, hang when commands come faster.
pub const SPACING: Duration = Duration::from_millis(50);
/// How long a readback, battery or firmware answer may take.
pub const WAIT: Duration = Duration::from_millis(200);
/// How often a connection with a battery read is read again.
pub const POLL: Duration = Duration::from_secs(60);
/// How long after the last accepted write the save goes out.
pub const SAVE_AFTER: Duration = Duration::from_secs(2);
/// How often a command the dongle answered busy (`40 ff`) is sent again.
pub const BUSY_RETRY: Duration = Duration::from_millis(100);
/// How long a command is resent to a busy dongle. The Aerox 9's is busy for
/// 1.2 to 1.8 s after a polling-rate change.
pub const BUSY_FOR: Duration = Duration::from_secs(3);

/// How a busy dongle answers every command.
const BUSY: [u8; 2] = [0x40, 0xFF];

pub struct SteelSeries;

pub static STEELSERIES: SteelSeries = SteelSeries;

impl Driver for SteelSeries {
    fn name(&self) -> &'static str {
        "steelseries"
    }

    fn claims(&self, interface: &HidInterface) -> bool {
        find(
            interface.vendor_id,
            interface.product_id,
            interface.interface_number,
        )
        .is_some()
    }

    fn start(&self, interface: &HidInterface) -> Box<dyn Session> {
        self.start_with(interface, Box::new(SystemClock))
    }
}

impl SteelSeries {
    /// A session that takes its time from `clock`.
    pub fn start_with(&self, interface: &HidInterface, clock: Box<dyn Clock>) -> Box<dyn Session> {
        let found = find(
            interface.vendor_id,
            interface.product_id,
            interface.interface_number,
        )
        .expect("a session is started only for an interface the driver claims");
        Box::new(Mouse {
            family: found.family,
            model: found.model,
            def: found.connection,
            usb: found.usb,
            clock,
            last_sent: None,
            online: false,
            battery: None,
            next_poll: None,
            save_due: None,
            raw_battery: None,
            raw_firmware: None,
        })
    }
}

/// One mouse over one connection.
struct Mouse {
    family: &'static Family,
    model: &'static Model,
    def: &'static ConnectionDef,
    usb: UsbId,
    clock: Box<dyn Clock>,
    last_sent: Option<Instant>,
    online: bool,
    /// As last reported: unknown while offline.
    battery: Option<Battery>,
    next_poll: Option<Instant>,
    save_due: Option<Instant>,
    /// The last answers, for the probe.
    raw_battery: Option<Vec<u8>>,
    raw_firmware: Option<Vec<u8>>,
}

impl Mouse {
    fn key(&self) -> String {
        self.model.key.into()
    }

    fn desc(&self) -> DeviceDesc {
        let mut details = vec![
            ("Connection".into(), self.def.connection.label().into()),
            ("USB ID".into(), self.usb.to_string()),
        ];
        if let Some(version) = self.firmware_version() {
            details.push(("Firmware".into(), version));
        }
        DeviceDesc {
            key: self.key(),
            name: self.model.name.into(),
            kind: DeviceKind::Mouse,
            support: self.model.support,
            via: None,
            connection: Some(self.def.connection),
            details,
            settings: self.family.settings.iter().map(SettingDef::spec).collect(),
        }
    }

    /// Sends a report, at least [`SPACING`] after the last one.
    fn send(&mut self, cx: &mut Cx, kind: ReportType, report: &[u8]) -> Result<(), TransportError> {
        if let Some(last) = self.last_sent {
            let due = last + SPACING;
            let now = self.clock.now();
            if now < due {
                self.clock.sleep(due - now);
            }
        }
        let sent = match kind {
            ReportType::Output => cx.io.write(report),
            ReportType::Feature => cx.io.write_feature(report),
        };
        self.last_sent = Some(self.clock.now());
        sent
    }

    /// Sends a report and waits up to [`WAIT`] for its answer.
    ///
    /// Without a readback, that's whatever comes back, as in rivalcfg. With
    /// one, it's a report that starts with the command's first byte; any other
    /// is a late answer to an earlier command, and is skipped. A busy answer
    /// (`40 ff`) has the command sent again every [`BUSY_RETRY`], for up to
    /// [`BUSY_FOR`] (docs/specs/2026-12-05-m1-steelseries.md, "Readback").
    fn ask(
        &mut self,
        cx: &mut Cx,
        kind: ReportType,
        report: &[u8],
    ) -> Result<Answer, TransportError> {
        let mut first = None;
        loop {
            self.send(cx, kind, report)?;
            let sent = self.clock.now();
            let first = *first.get_or_insert(sent);
            let answer = self.answer(cx, report)?;
            if self.def.readback.is_none() || !answer.starts_with(&BUSY) {
                return Ok(Answer::Taken(answer));
            }
            if sent + BUSY_RETRY > first + BUSY_FOR {
                return Ok(Answer::Busy(answer));
            }
            self.clock.sleep(BUSY_RETRY);
        }
    }

    /// The first report within [`WAIT`] that answers `report`: see [`Mouse::ask`].
    fn answer(&mut self, cx: &mut Cx, report: &[u8]) -> Result<Vec<u8>, TransportError> {
        let deadline = self.clock.now() + WAIT;
        loop {
            let answer = cx.io.read(deadline)?;
            // The report id comes before the command.
            let echoes = answer.first() == report.get(1);
            if self.def.readback.is_none() || echoes || answer.starts_with(&BUSY) {
                return Ok(answer);
            }
        }
    }

    fn request(&mut self, cx: &mut Cx, request: &Request) -> Result<Answer, TransportError> {
        let (kind, report) = codec::request(request);
        self.ask(cx, kind, &report)
    }

    /// What the battery read says, if the connection has one. The next poll
    /// is due [`POLL`] after any read.
    fn read_battery(&mut self, cx: &mut Cx) -> BatteryRead {
        let Some(read) = self.def.battery else {
            return BatteryRead::Level(None);
        };
        let answer = self.request(cx, &read.request);
        self.next_poll = Some(self.clock.now() + POLL);
        match answer {
            Ok(Answer::Taken(answer)) => {
                let level = decode_battery(read.codec, &answer);
                self.raw_battery = Some(answer);
                BatteryRead::Level(level)
            }
            Ok(Answer::Busy(answer)) => {
                self.raw_battery = Some(answer);
                BatteryRead::Busy
            }
            Err(_) => {
                self.raw_battery = None;
                BatteryRead::Level(None)
            }
        }
    }

    /// Reads the battery and shows what changed. The read answering with a
    /// level is what makes the connection online; a busy dongle tells nothing.
    fn poll(&mut self, cx: &mut Cx) {
        if self.def.battery.is_some()
            && let BatteryRead::Level(battery) = self.read_battery(cx)
        {
            self.show(cx, battery.is_some(), battery);
        }
    }

    /// Reports the online state and battery, where they changed.
    fn show(&mut self, cx: &mut Cx, online: bool, battery: Option<Battery>) {
        let key = self.key();
        if online != self.online {
            self.online = online;
            if online {
                cx.emit(SessionEvent::Online {
                    key: key.clone(),
                    values: Map::new(),
                });
            } else {
                // Offline says the battery is unknown too.
                self.battery = None;
                cx.emit(SessionEvent::Offline { key: key.clone() });
            }
        }
        if online && battery != self.battery {
            self.battery = battery.clone();
            cx.emit(SessionEvent::Battery { key, battery });
        }
    }

    fn read_firmware(&mut self, cx: &mut Cx) {
        if let Some(request) = self.def.firmware {
            self.raw_firmware = match self.request(cx, &request) {
                Ok(Answer::Taken(answer)) => Some(answer),
                _ => None,
            };
        }
    }

    /// The answer's first bytes, as `1.33`.
    fn firmware_version(&self) -> Option<String> {
        let request = self.def.firmware?;
        let answer = self.raw_firmware.as_ref()?;
        let parts: Vec<String> = answer
            .iter()
            .take(request.response_length)
            .map(u8::to_string)
            .collect();
        Some(parts.join("."))
    }

    fn save(&mut self, cx: &mut Cx) {
        self.save_due = None;
        let (kind, report) = codec::request(&self.def.save);
        // If this fails, the mouse is gone or stayed busy: there's no one
        // left to tell.
        let _ = if self.def.readback.is_some() {
            self.ask(cx, kind, &report).map(drop)
        } else {
            self.send(cx, kind, &report)
        };
    }
}

impl Session for Mouse {
    fn start(&mut self, cx: &mut Cx) {
        // With a battery read, online is that read answering; without one,
        // there's nothing to read, and the open interface is all there is.
        // A busy dongle leaves the mouse as it starts: offline.
        let battery = match self.read_battery(cx) {
            BatteryRead::Level(battery) => battery,
            BatteryRead::Busy => None,
        };
        let online = self.def.battery.is_none() || battery.is_some();
        // Firmware goes in the description, so it's read now, from a mouse
        // that's online. Only wired-only mice have a firmware read today; a
        // definition with both reads would show no firmware for a mouse that
        // was asleep at start-up.
        if online {
            self.read_firmware(cx);
        }
        cx.emit(SessionEvent::Appeared(self.desc()));
        self.show(cx, online, battery);
    }

    fn read(&mut self, _cx: &mut Cx, _key: &str, setting: &str) -> Result<Value, DriverError> {
        Err(DriverError::Rejected(format!(
            "{setting} can't be read: SteelSeries mice only take values"
        )))
    }

    fn write(
        &mut self,
        cx: &mut Cx,
        _key: &str,
        setting: &str,
        value: &Value,
    ) -> Result<Value, DriverError> {
        let def = self
            .family
            .settings
            .iter()
            .find(|s| s.id == setting)
            .ok_or_else(|| DriverError::Rejected(format!("no setting {setting}")))?;
        let (kind, report) = codec::encode(def, self.def.connection, value)?;
        if self.def.readback.is_some() {
            match self.ask(cx, kind, &report) {
                Ok(Answer::Taken(_)) => {}
                Ok(Answer::Busy(_)) => {
                    return Err(DriverError::Rejected(
                        "the mouse is busy; try again in a moment".into(),
                    ));
                }
                Err(TransportError::Timeout) => {
                    // Asleep since the last poll, perhaps: find out.
                    self.poll(cx);
                    return Err(DriverError::Rejected("the mouse didn't answer".into()));
                }
                Err(e) => return Err(e.into()),
            }
        } else {
            self.send(cx, kind, &report)?;
        }
        self.save_due = Some(self.clock.now() + SAVE_AFTER);
        Ok(value.clone())
    }

    fn probe(&mut self, cx: &mut Cx, _key: &str) -> Value {
        self.poll(cx);
        self.read_firmware(cx);
        json!({
            "model": self.model.key,
            "name": self.model.name,
            "support": self.model.support,
            "definition": self.family.file,
            "sources": self.family.sources,
            "connection": self.def.connection.label(),
            "usb": self.usb.to_string(),
            "interface": self.def.interface,
            "online": self.online,
            "battery": self.raw_battery.as_deref().map(to_hex),
            "firmware": self.raw_firmware.as_deref().map(to_hex),
        })
    }

    fn next_timer(&self) -> Option<Instant> {
        [self.save_due, self.next_poll].into_iter().flatten().min()
    }

    fn timer(&mut self, cx: &mut Cx) {
        let now = self.clock.now();
        if self.save_due.is_some_and(|due| due <= now) {
            self.save(cx);
        }
        if self.next_poll.is_some_and(|due| due <= now) {
            self.poll(cx);
        }
    }

    fn check(&mut self, cx: &mut Cx, _key: &str) {
        if !self.online {
            self.poll(cx);
        }
    }

    fn stop(&mut self, cx: &mut Cx) {
        if self.save_due.is_some() {
            self.save(cx);
        }
    }
}

/// What came back for a command.
enum Answer {
    /// Its answer.
    Taken(Vec<u8>),
    /// The dongle's last busy answer, after [`BUSY_FOR`] of them.
    Busy(Vec<u8>),
}

/// What a battery read learned.
enum BatteryRead {
    /// A level, or `None` when there's no answer with one.
    Level(Option<Battery>),
    /// Nothing: the dongle stayed busy.
    Busy,
}

/// A battery answer, or `None` when it holds no level from 0 to 100.
fn decode_battery(codec: BatteryCodec, answer: &[u8]) -> Option<Battery> {
    let (level, charging) = match codec {
        // ((data[1] & ~0x80) - 1) * 5, charging in bit 7.
        BatteryCodec::V1 => {
            let byte = *answer.get(1)?;
            ((i32::from(byte & 0x7F) - 1) * 5, Some(byte & 0x80 != 0))
        }
        // data[0], charging in data[2].
        BatteryCodec::V2 => (
            i32::from(*answer.first()?),
            answer.get(2).map(|byte| *byte != 0),
        ),
    };
    let level = u8::try_from(level).ok().filter(|level| *level <= 100)?;
    let state = match charging {
        Some(true) if level == 100 => BatteryState::Full,
        Some(true) => BatteryState::Charging,
        Some(false) => BatteryState::Discharging,
        None => BatteryState::Unknown,
    };
    Some(Battery {
        level: Some(level),
        state,
        voltage_mv: None,
    })
}
