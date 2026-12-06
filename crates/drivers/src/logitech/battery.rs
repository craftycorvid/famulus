// SPDX-License-Identifier: GPL-3.0-or-later
//! Battery: reading it from the first source a device has, in Solaar's
//! order, and the battery events devices broadcast.
//!
//! Ported from Solaar 1.1.20: logitech_receiver/hidpp20.py (`get_battery`,
//! the `decipher_*` functions, `estimate_battery_level_percentage`),
//! hidpp10.py (`get_battery`, `parse_battery_status`), common.py
//! (`Battery`), device.py (`set_battery_info`) and notifications.py (the
//! battery and solar notifications). Solaar: Copyright (C) 2012-2013 Daniel
//! Pavel, and contributors; GPL-2.0-or-later.

use super::channel::{Channel, FeatureTable, soft};
use super::hidpp::Error;
use famulus_model::{Battery, BatteryState};

/// The HID++ 2.0 battery features.
pub const STATUS: u16 = 0x1000;
pub const VOLTAGE: u16 = 0x1001;
pub const UNIFIED: u16 = 0x1004;
pub const ADC: u16 = 0x1F20;
pub const SOLAR: u16 = 0x4301;

/// What a battery read got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// `None` without a source, or for a reply outside 0–100.
    pub battery: Option<Battery>,
    /// The reply, for probes.
    pub reply: Option<Vec<u8>>,
}

/// What a battery notification says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A new reading: `None` outside 0–100.
    Battery(Option<Battery>),
    /// A headset gone inactive (`0x1F20` without a measurement).
    Inactive,
}

/// The sources Solaar reads from, in its order.
const SOURCES: [u16; 4] = [STATUS, VOLTAGE, UNIFIED, ADC];

/// The HID++ 1.0 battery registers.
const BATTERY_STATUS: u8 = 0x07;
const BATTERY_CHARGE: u8 = 0x0D;

/// The battery feature the device reads from, if any: the first it has, in
/// Solaar's order.
pub fn source(table: &FeatureTable) -> Option<u16> {
    SOURCES.into_iter().find(|&feature| table.has(feature))
}

/// Reads the battery. For HID++ 2.0, from [`source`]; an error reply fails
/// the read, as it means the device isn't there to answer (an inactive
/// headset). For HID++ 1.0, from the registers the descriptor lists; with
/// neither listed, `0x0D` then `0x07`, keeping in `registers` the one that
/// answers. A register refused reads as no battery.
pub fn read(
    ch: &mut dyn Channel,
    hidpp10: bool,
    registers: &mut Vec<u16>,
) -> Result<Reading, Error> {
    if hidpp10 {
        return read_register(ch, registers);
    }
    let Some(feature) = source(ch.table()) else {
        return Ok(Reading {
            battery: None,
            reply: None,
        });
    };
    let function = if feature == UNIFIED { 1 } else { 0 };
    let reply = ch.feature(feature, function, &[])?;
    let raw = match feature {
        STATUS => Some(status(&reply)),
        VOLTAGE => Some(voltage(&reply)),
        UNIFIED => Some(unified(&reply)),
        _ => adc(&reply),
    };
    Ok(Reading {
        battery: raw.and_then(Raw::battery),
        reply: Some(reply),
    })
}

fn read_register(ch: &mut dyn Channel, registers: &mut Vec<u16>) -> Result<Reading, Error> {
    let reading = |register: u8, reply: Option<Vec<u8>>| Reading {
        battery: reply
            .as_deref()
            .and_then(|r| register_battery(register, r))
            .and_then(Raw::battery),
        reply,
    };
    for register in [BATTERY_STATUS, BATTERY_CHARGE] {
        if registers.contains(&u16::from(register)) {
            let reply = answered(ch.register(0x81, register, &[]))?;
            return Ok(reading(register, reply));
        }
    }
    // The descriptor doesn't say: try both, and keep the one that answers.
    for register in [BATTERY_CHARGE, BATTERY_STATUS] {
        if let Some(reply) = answered(ch.register(0x81, register, &[]))? {
            registers.push(u16::from(register));
            return Ok(reading(register, Some(reply)));
        }
    }
    Ok(Reading {
        battery: None,
        reply: None,
    })
}

/// A register refused is no answer; a device that can't be reached isn't.
fn answered(result: Result<Vec<u8>, Error>) -> Result<Option<Vec<u8>>, Error> {
    match result {
        Ok(reply) => Ok(Some(reply)),
        Err(Error::Refused(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// What a HID++ 2.0 notification from `feature` says about the battery, if
/// it's a battery notification. A solar keyboard's light check button asks
/// for a new run of reports, as Solaar does.
pub fn notification(
    ch: &mut dyn Channel,
    feature: u16,
    address: u8,
    data: &[u8],
) -> Result<Option<Event>, Error> {
    let raw = match (feature, address) {
        (STATUS, 0x00) => status(data),
        (VOLTAGE, 0x00) => voltage(data),
        (UNIFIED, 0x00) => unified(data),
        (ADC, 0x00) => match adc(data) {
            Some(raw) => raw,
            // Without a measurement, the headset went inactive.
            None => return Ok(Some(Event::Inactive)),
        },
        (SOLAR, _) => {
            if data.get(5..9) != Some(b"GOOD".as_slice()) {
                return Ok(None);
            }
            let charge = i64::from(data[0]);
            let lux = u16::from_be_bytes([data[1], data[2]]);
            match address {
                0x00 => Raw::new(Some(charge), Some(Status::Discharging), None),
                0x10 => {
                    let status = if lux > 200 {
                        Status::Recharging
                    } else {
                        Status::Discharging
                    };
                    Raw::new(Some(charge), Some(status), None)
                }
                0x20 => {
                    // The light check button: 15 reports, 2 s apart.
                    soft(ch.feature(SOLAR, 0, &[15, 2]))?;
                    return Ok(None);
                }
                _ => return Ok(None),
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(Event::Battery(raw.battery())))
}

/// What a HID++ 1.0 battery notification (sub-ID `0x07` or `0x0D`) says.
pub fn register_notification(sub_id: u8, address: u8, data: &[u8]) -> Option<Event> {
    // The address byte is the reply's first.
    let mut reply = vec![address];
    reply.extend_from_slice(data);
    register_battery(sub_id, &reply).map(|raw| Event::Battery(raw.battery()))
}

/// A reading without a level keeps the last one, as Solaar does.
pub fn keep_level(previous: Option<&Battery>, mut battery: Battery) -> Battery {
    if battery.level.is_none() {
        battery.level = previous.and_then(|p| p.level);
    }
    battery
}

/// Solaar's battery statuses (common.BatteryStatus).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Discharging,
    Recharging,
    AlmostFull,
    Full,
    SlowRecharge,
    InvalidBattery,
    ThermalError,
}

impl Status {
    fn from_byte(byte: u8) -> Option<Status> {
        Some(match byte {
            0x00 => Status::Discharging,
            0x01 => Status::Recharging,
            0x02 => Status::AlmostFull,
            0x03 => Status::Full,
            0x04 => Status::SlowRecharge,
            0x05 => Status::InvalidBattery,
            0x06 => Status::ThermalError,
            _ => return None,
        })
    }
}

/// A reading as Solaar's `Battery` has it.
struct Raw {
    level: Option<i64>,
    status: Option<Status>,
    voltage: Option<u32>,
}

impl Raw {
    /// As `Battery.__post_init__`: a level from the status when there's none.
    fn new(level: Option<i64>, status: Option<Status>, voltage: Option<u32>) -> Raw {
        let level = level.or(match status {
            Some(Status::Full) => Some(FULL),
            Some(Status::AlmostFull | Status::Recharging) => Some(GOOD),
            Some(Status::SlowRecharge) => Some(LOW),
            _ => None,
        });
        Raw {
            level,
            status,
            voltage,
        }
    }

    /// In Famulus form: `None` for a level outside 0–100.
    fn battery(self) -> Option<Battery> {
        let level = match self.level {
            Some(level) => Some(u8::try_from(level).ok().filter(|l| *l <= 100)?),
            None => None,
        };
        let state = match self.status {
            Some(Status::Discharging) => BatteryState::Discharging,
            Some(Status::Recharging | Status::AlmostFull | Status::SlowRecharge) => {
                BatteryState::Charging
            }
            Some(Status::Full) => BatteryState::Full,
            Some(Status::InvalidBattery | Status::ThermalError) | None => BatteryState::Unknown,
        };
        Some(Battery {
            level,
            state,
            voltage_mv: self.voltage,
        })
    }
}

// Solaar's approximate levels (BatteryLevelApproximation, ChargeLevel).
const EMPTY: i64 = 0;
const CRITICAL: i64 = 5;
const LOW: i64 = 20;
const GOOD: i64 = 50;
const FULL: i64 = 90;

/// A reply's byte, or 0 past its end.
fn at(data: &[u8], i: usize) -> u8 {
    data.get(i).copied().unwrap_or(0)
}

/// `decipher_battery_status`: level (0 is none), next level, status.
fn status(data: &[u8]) -> Raw {
    let level = at(data, 0);
    Raw::new(
        (level != 0).then_some(i64::from(level)),
        Status::from_byte(at(data, 2)),
        None,
    )
}

/// `decipher_battery_voltage`: millivolts, then flags.
fn voltage(data: &[u8]) -> Raw {
    let millivolts = u16::from_be_bytes([at(data, 0), at(data, 1)]);
    let flags = at(data, 2);
    let mut status = Status::Discharging;
    let mut level = GOOD;
    if flags & 0x80 != 0 {
        status = Status::Recharging;
        if flags & 0x01 != 0 {
            level = FULL;
            status = Status::Full;
        }
    }
    if flags & 0x08 != 0 {
        // Fast charging: no change.
    } else if flags & 0x10 != 0 {
        status = Status::SlowRecharge;
    } else if flags & 0x20 != 0 {
        level = CRITICAL;
    }
    // An estimate of 0 keeps the level above.
    let estimate = estimate(millivolts);
    if estimate != 0 {
        level = estimate;
    }
    Raw::new(Some(level), Some(status), Some(u32::from(millivolts)))
}

/// `decipher_battery_unified`: a percentage, or else an approximate level.
fn unified(data: &[u8]) -> Raw {
    let approximate = match at(data, 1) {
        8 => FULL,
        4 => GOOD,
        2 => LOW,
        1 => CRITICAL,
        _ => EMPTY,
    };
    let percent = at(data, 0);
    let level = if percent != 0 {
        i64::from(percent)
    } else {
        approximate
    };
    Raw::new(Some(level), Status::from_byte(at(data, 2)), None)
}

/// `decipher_adc_measurement`: millivolts, then flags; nothing without a
/// measurement.
fn adc(data: &[u8]) -> Option<Raw> {
    let millivolts = u16::from_be_bytes([at(data, 0), at(data, 1)]);
    let flags = at(data, 2);
    if flags & 0x01 == 0 {
        return None;
    }
    let status = if flags & 0x02 != 0 {
        Status::Recharging
    } else {
        Status::Discharging
    };
    Some(Raw::new(
        Some(estimate(millivolts)),
        Some(status),
        Some(u32::from(millivolts)),
    ))
}

/// `estimate_battery_level_percentage`: a level from millivolts, along
/// Solaar's table, rounded as Python rounds (half to even).
fn estimate(millivolts: u16) -> i64 {
    const TABLE: [(i64, i64); 13] = [
        (4186, 100),
        (4067, 90),
        (3989, 80),
        (3922, 70),
        (3859, 60),
        (3811, 50),
        (3778, 40),
        (3751, 30),
        (3717, 20),
        (3671, 10),
        (3646, 5),
        (3579, 2),
        (3500, 0),
    ];
    let v = i64::from(millivolts);
    if v >= TABLE[0].0 {
        return TABLE[0].1;
    }
    if v <= TABLE[TABLE.len() - 1].0 {
        return TABLE[TABLE.len() - 1].1;
    }
    for pair in TABLE.windows(2) {
        let ((v_high, p_high), (v_low, p_low)) = (pair[0], pair[1]);
        if v_low <= v && v <= v_high {
            let percent =
                p_low as f64 + ((p_high - p_low) * (v - v_low)) as f64 / (v_high - v_low) as f64;
            return percent.round_ties_even() as i64;
        }
    }
    0
}

/// `parse_battery_status`: a HID++ 1.0 battery register's reply.
fn register_battery(register: u8, reply: &[u8]) -> Option<Raw> {
    match register {
        BATTERY_CHARGE => {
            let status = match at(reply, 2) & 0xF0 {
                0x30 => Some(Status::Discharging),
                0x50 => Some(Status::Recharging),
                0x90 => Some(Status::Full),
                _ => None,
            };
            Some(Raw::new(Some(i64::from(at(reply, 0))), status, None))
        }
        BATTERY_STATUS => {
            let (status_byte, charging) = (at(reply, 0), at(reply, 1));
            let status = if charging == 0x00 {
                Some(Status::Discharging)
            } else if charging & 0x21 == 0x21 {
                Some(Status::Recharging)
            } else if charging & 0x22 == 0x22 {
                Some(Status::Full)
            } else {
                None
            };
            let level = match status_byte {
                7 => FULL,
                5 => GOOD,
                3 => LOW,
                1 => CRITICAL,
                _ => EMPTY,
            };
            // A charging notification may come without a level.
            let level = (charging & 0x03 == 0 || status_byte != 0).then_some(level);
            Some(Raw::new(level, status, None))
        }
        _ => None,
    }
}
