// SPDX-License-Identifier: GPL-3.0-or-later
//! DPI, report rate and onboard profiles.
//!
//! Ported from Solaar 1.1.20: logitech_receiver/settings_templates.py
//! (`produce_dpi_list`, `AdjustableDpi`, `ExtendedAdjustableDpi`,
//! `ReportRate`, `ExtendedReportRate`, `OnboardProfiles`) and hidpp20.py
//! (`OnboardProfiles.get_profile_headers`). Solaar: Copyright (C) 2012-2013
//! Daniel Pavel, and contributors; GPL-2.0-or-later.

use super::super::channel::Channel;
use super::super::hidpp::Error;
use super::{Complex, Custom, Setting, at, choices, invalid, spec, word};
use famulus_model::Kind;
use serde_json::{Value, json};

const ADJUSTABLE_DPI: u16 = 0x2201;
const EXTENDED_DPI: u16 = 0x2202;
const REPORT_RATE: u16 = 0x8060;
const EXTENDED_REPORT_RATE: u16 = 0x8061;
const ONBOARD_PROFILES: u16 = 0x8100;

pub(super) const CLASSES: &[Complex] = &[
    Complex {
        class: "OnboardProfiles",
        feature: ONBOARD_PROFILES,
        min_version: 0,
        build: onboard_profiles,
    },
    Complex {
        class: "ReportRate",
        feature: REPORT_RATE,
        min_version: 0,
        build: report_rate,
    },
    Complex {
        class: "ExtendedReportRate",
        feature: EXTENDED_REPORT_RATE,
        min_version: 0,
        build: extended_report_rate,
    },
    Complex {
        class: "AdjustableDpi",
        feature: ADJUSTABLE_DPI,
        min_version: 0,
        build: adjustable_dpi,
    },
    Complex {
        class: "ExtendedAdjustableDpi",
        feature: EXTENDED_DPI,
        min_version: 0,
        build: extended_dpi,
    },
];

const DPI_LABEL: &str = "Sensitivity (DPI)";
const DPI_TEXT: &str =
    "Mouse movement sensitivity. May need Onboard Profiles set to Disable to be effective.";
const RATE_LABEL: &str = "Report Rate";
const RATE_TEXT: &str = "Frequency of device movement reports. May need Onboard Profiles set \
    to Disable to be effective.";

/// `produce_dpi_list`: the DPI values a sensor offers, read in chunks
/// until two zero bytes; a word with its top three bits set is a step,
/// followed by the last value of the run.
fn dpi_list(
    ch: &mut dyn Channel,
    feature: u16,
    function: u8,
    ignore: usize,
    direction: u8,
) -> Result<Vec<i64>, Error> {
    let mut bytes = Vec::new();
    for chunk in 0..=u8::MAX {
        let reply = ch.feature(feature, function, &[0x00, direction, chunk])?;
        bytes.extend_from_slice(reply.get(ignore..).unwrap_or(&[]));
        if bytes.ends_with(&[0x00, 0x00]) {
            break;
        }
    }
    let mut list: Vec<i64> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let value = if i + 1 < bytes.len() {
            word(&bytes, i)
        } else {
            i64::from(bytes[i])
        };
        if value == 0 {
            break;
        }
        if value >> 13 == 0b111 {
            let step = value & 0x1FFF;
            let last = word(&bytes, i + 2);
            let Some(&previous) = list.last().filter(|p| last > **p && step > 0) else {
                return Err(Error::Invalid(format!(
                    "an invalid DPI list step: {value:#06x}"
                )));
            };
            list.extend((previous + step..=last).step_by(step as usize));
            i += 4;
        } else {
            list.push(value);
            i += 2;
        }
    }
    Ok(list)
}

fn dpi_choices(list: &[i64]) -> Vec<famulus_model::Choice> {
    let labels: Vec<String> = list.iter().map(i64::to_string).collect();
    choices(list.iter().copied().zip(labels.iter().map(String::as_str)))
}

/// `AdjustableDpi`: one sensor's DPI, from its list.
struct AdjustableDpi {
    list: Vec<i64>,
}

fn adjustable_dpi(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let list = dpi_list(ch, ADJUSTABLE_DPI, 1, 1, 0)?;
    if list.is_empty() {
        return Ok(Vec::new());
    }
    let spec = spec("dpi", DPI_LABEL, DPI_TEXT, Kind::Choice).choices(dpi_choices(&list));
    Ok(vec![Setting::custom(
        "AdjustableDpi",
        spec,
        AdjustableDpi { list },
    )])
}

impl Custom for AdjustableDpi {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let reply = ch.feature(ADJUSTABLE_DPI, 2, &[])?;
        // Unset: the default.
        let dpi = match word(&reply, 1) {
            0 => word(&reply, 3),
            dpi => dpi,
        };
        if !self.list.contains(&dpi) {
            return Err(Error::Invalid(format!(
                "the device holds {dpi} DPI, which isn't in its list"
            )));
        }
        Ok(dpi.into())
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let dpi = value
            .as_i64()
            .filter(|d| self.list.contains(d))
            .ok_or_else(|| invalid("dpi", value))?;
        let [hi, lo] = (dpi as u16).to_be_bytes();
        ch.feature(ADJUSTABLE_DPI, 3, &[0x00, hi, lo])?;
        Ok(())
    }
}

/// `ExtendedAdjustableDpi`: X, and Y and the lift-off distance where the
/// sensor has them, read and written together.
struct ExtendedDpi {
    x: Vec<i64>,
    y: Option<Vec<i64>>,
    lift_off: bool,
}

const LIFT_OFF: &[(i64, &str)] = &[(0, "LOW"), (1, "MEDIUM"), (2, "HIGH")];
const X: i64 = 0;
const Y: i64 = 1;
const LOD: i64 = 2;

fn extended_dpi(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let flags = at(&ch.feature(EXTENDED_DPI, 1, &[0x00])?, 2);
    let x = dpi_list(ch, EXTENDED_DPI, 2, 3, 0)?;
    let y = if flags & 0x01 != 0 {
        Some(dpi_list(ch, EXTENDED_DPI, 2, 3, 1)?)
    } else {
        None
    };
    let lift_off = flags & 0x02 != 0;
    let mut keys = vec![(json!(X), "X".to_string())];
    let mut key_choices = vec![(json!(X), dpi_choices(&x))];
    if let Some(y) = &y {
        keys.push((json!(Y), "Y".into()));
        key_choices.push((json!(Y), dpi_choices(y)));
    }
    if lift_off {
        keys.push((json!(LOD), "LOD".into()));
        key_choices.push((json!(LOD), choices(LIFT_OFF.iter().copied())));
    }
    let spec = spec("dpi_extended", DPI_LABEL, DPI_TEXT, Kind::ChoiceMap)
        .keys(keys)
        .key_choices(key_choices);
    Ok(vec![Setting::custom(
        "ExtendedAdjustableDpi",
        spec,
        ExtendedDpi { x, y, lift_off },
    )])
}

impl ExtendedDpi {
    /// The value's item for `key`, if it's one of `allowed`.
    fn item(value: &Value, key: i64, allowed: impl Fn(i64) -> bool) -> Result<i64, Error> {
        value
            .as_array()
            .and_then(|pairs| {
                pairs.iter().find_map(|pair| {
                    let pair = pair.as_array()?;
                    (pair.first()?.as_i64()? == key).then(|| pair.get(1)?.as_i64())?
                })
            })
            .filter(|item| allowed(*item))
            .ok_or_else(|| invalid("dpi_extended", value))
    }
}

impl Custom for ExtendedDpi {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let reply = ch.feature(EXTENDED_DPI, 5, &[])?;
        let outside = |what: &str, value: i64| {
            Error::Invalid(format!(
                "the device holds {value} for {what}, which isn't one of its choices"
            ))
        };
        // Solaar means to take the default when X or Y is unset, but never
        // does: it compares bytes with a number.
        let x = word(&reply, 1);
        if !self.x.contains(&x) {
            return Err(outside("X", x));
        }
        let mut value = vec![json!([X, x])];
        if let Some(list) = &self.y {
            let y = word(&reply, 5);
            if !list.contains(&y) {
                return Err(outside("Y", y));
            }
            value.push(json!([Y, y]));
        }
        if self.lift_off {
            let lod = i64::from(at(&reply, 9));
            if !LIFT_OFF.iter().any(|(v, _)| *v == lod) {
                return Err(outside("the lift-off distance", lod));
            }
            value.push(json!([LOD, lod]));
        }
        Ok(Value::Array(value))
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let x = Self::item(value, X, |x| self.x.contains(&x))?;
        let mut data = vec![0x00];
        data.extend_from_slice(&(x as u16).to_be_bytes());
        match &self.y {
            Some(list) => {
                let y = Self::item(value, Y, |y| list.contains(&y))?;
                data.extend_from_slice(&(y as u16).to_be_bytes());
            }
            None => data.extend_from_slice(&[0x00, 0x00]),
        }
        if self.lift_off {
            let lod = Self::item(value, LOD, |l| LIFT_OFF.iter().any(|(v, _)| *v == l))?;
            data.push(lod as u8);
        } else {
            data.push(0x00);
        }
        ch.feature(EXTENDED_DPI, 6, &data)?;
        Ok(())
    }
}

/// A report rate setting: the device's own numbers for the rates it
/// offers, and each one's rate in Hz.
struct Rate {
    feature: u16,
    read: u8,
    write: u8,
    /// The read asks for the connection in use: 0x01 wireless, 0x00 wired.
    /// Solaar reads with no parameter, which gives the wired rate.
    per_connection: bool,
    /// (the device's number, Hz)
    rates: Vec<(u8, i64)>,
}

/// `ReportRate`'s choices: intervals of 1 to 8 ms.
const INTERVALS: [i64; 8] = [1000, 500, 333, 250, 200, 167, 143, 125];
/// `ExtendedReportRate`'s: 8 ms down to 125 µs.
const EXTENDED_RATES: [i64; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];

fn rate_setting(class: &'static str, name: &str, rate: Rate) -> Option<Setting> {
    if rate.rates.is_empty() {
        return None;
    }
    let labels: Vec<String> = rate
        .rates
        .iter()
        .map(|(_, hz)| format!("{hz} Hz"))
        .collect();
    let list = rate
        .rates
        .iter()
        .map(|(_, hz)| *hz)
        .zip(labels.iter().map(String::as_str));
    let spec = spec(name, RATE_LABEL, RATE_TEXT, Kind::Choice).choices(choices(list));
    Some(Setting::custom(class, spec, rate))
}

fn report_rate(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let flags = at(&ch.feature(REPORT_RATE, 0, &[])?, 0);
    let rates = (0..8)
        .filter(|i| flags >> i & 0x01 != 0)
        .map(|i| (i + 1, INTERVALS[usize::from(i)]))
        .collect();
    let rate = Rate {
        feature: REPORT_RATE,
        read: 1,
        write: 2,
        per_connection: false,
        rates,
    };
    Ok(rate_setting("ReportRate", "report_rate", rate)
        .into_iter()
        .collect())
}

fn extended_report_rate(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let flags = word(&ch.feature(EXTENDED_REPORT_RATE, 1, &[])?, 0);
    let rates = (0..7)
        .filter(|i| flags >> i & 0x01 != 0)
        .map(|i| (i, EXTENDED_RATES[usize::from(i)]))
        .collect();
    let rate = Rate {
        feature: EXTENDED_REPORT_RATE,
        read: 2,
        write: 3,
        per_connection: true,
        rates,
    };
    Ok(
        rate_setting("ExtendedReportRate", "report_rate_extended", rate)
            .into_iter()
            .collect(),
    )
}

impl Custom for Rate {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let connection = [u8::from(ch.wireless())];
        let params: &[u8] = if self.per_connection {
            &connection
        } else {
            &[]
        };
        let number = at(&ch.feature(self.feature, self.read, params)?, 0);
        self.rates
            .iter()
            .find(|(n, _)| *n == number)
            .map(|(_, hz)| json!(hz))
            .ok_or_else(|| {
                Error::Invalid(format!(
                    "the device holds report rate {number}, which isn't one it offers"
                ))
            })
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let number = self
            .rates
            .iter()
            .find(|(_, hz)| Some(*hz) == value.as_i64())
            .map(|(n, _)| *n)
            .ok_or_else(|| invalid("the report rate", value))?;
        ch.feature(self.feature, self.write, &[number])?;
        Ok(())
    }
}

/// `OnboardProfiles`: Disabled (host mode), or one of the enabled profiles.
struct Onboard {
    profiles: Vec<i64>,
}

const HOST_MODE: u8 = 0x02;
const ONBOARD_MODE: u8 = 0x01;

/// `get_profile_headers`: each profile's sector and whether it's enabled,
/// 4 bytes at a time, from flash or, if that's empty, from ROM.
fn profile_headers(ch: &mut dyn Channel) -> Result<Vec<(i64, bool)>, Error> {
    let mut chunk = ch.feature(ONBOARD_PROFILES, 5, &[0, 0, 0, 0])?;
    let mut memory = 0x00;
    let empty = |c: &[u8]| {
        let head = [at(c, 0), at(c, 1), at(c, 2), at(c, 3)];
        head == [0x00; 4] || head == [0xFF; 4]
    };
    if empty(&chunk) {
        memory = 0x01;
        chunk = ch.feature(ONBOARD_PROFILES, 5, &[memory, 0, 0, 0])?;
    }
    let mut headers = Vec::new();
    let mut i: u8 = 0;
    while [at(&chunk, 0), at(&chunk, 1)] != [0xFF, 0xFF] {
        headers.push((word(&chunk, 0), at(&chunk, 2) != 0));
        i = i
            .checked_add(1)
            .filter(|i| *i < 64)
            .ok_or_else(|| Error::Invalid("too many onboard profiles".into()))?;
        chunk = ch.feature(ONBOARD_PROFILES, 5, &[memory, 0, 0, i * 4])?;
    }
    Ok(headers)
}

fn profile_label(sector: i64) -> Option<String> {
    match sector {
        1..=15 => Some(format!("Profile {sector}")),
        0x101..=0x10F => Some(format!("Read-Only Profile {}", sector - 0x100)),
        _ => None,
    }
}

fn onboard_profiles(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let mut profiles = vec![(0, "Disabled".to_string())];
    for (sector, enabled) in profile_headers(ch)? {
        if let Some(label) = profile_label(sector).filter(|_| enabled) {
            profiles.push((sector, label));
        }
    }
    if profiles.len() < 2 {
        return Ok(Vec::new());
    }
    let spec = spec(
        "onboard_profiles",
        "Onboard Profiles",
        "Enable an onboard profile, which controls report rate, sensitivity, and button actions",
        Kind::Choice,
    )
    .choices(choices(profiles.iter().map(|(v, l)| (*v, l.as_str()))));
    let profiles = profiles.into_iter().map(|(v, _)| v).collect();
    Ok(vec![Setting::custom(
        "OnboardProfiles",
        spec,
        Onboard { profiles },
    )])
}

impl Custom for Onboard {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let mode = at(&ch.feature(ONBOARD_PROFILES, 2, &[])?, 0);
        let profile = if mode == ONBOARD_MODE {
            word(&ch.feature(ONBOARD_PROFILES, 4, &[])?, 0)
        } else {
            0
        };
        if !self.profiles.contains(&profile) {
            return Err(Error::Invalid(format!(
                "the device holds profile {profile}, which isn't one it offers"
            )));
        }
        Ok(profile.into())
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let profile = value
            .as_i64()
            .filter(|p| self.profiles.contains(p))
            .ok_or_else(|| invalid("onboard_profiles", value))?;
        if profile == 0 {
            ch.feature(ONBOARD_PROFILES, 1, &[HOST_MODE])?;
        } else {
            ch.feature(ONBOARD_PROFILES, 1, &[ONBOARD_MODE])?;
            ch.feature(ONBOARD_PROFILES, 3, &(profile as u16).to_be_bytes())?;
        }
        Ok(())
    }
}
