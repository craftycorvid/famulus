// SPDX-License-Identifier: GPL-3.0-or-later
//! Hosts and platforms, M-key LEDs and disabled keys, haptics, and force
//! and analog buttons.
//!
//! Ported from Solaar 1.1.20: logitech_receiver/settings_templates.py
//! (`ChangeHost`, `Multiplatform`, `MKeyLEDs`, `DisableKeyboardKeys`,
//! `HapticLevel`, `PlayHapticWaveForm`, `ForceSensing`,
//! `AnalogButtonTuning` and its `_AnalogButton*RW` classes), hidpp20.py
//! (`get_host_names`, `ForceSensingButton`), hidpp20_constants.py
//! (`HapticWaveForms`), special_keys.py (`DISABLE`), settings_validator.py
//! (`ChoicesValidator`, `BitFieldValidator`, `RangeValidator`) and
//! settings_new.py (`Settings`). Solaar: Copyright (C) 2012-2013 Daniel
//! Pavel, and contributors; GPL-2.0-or-later.

use super::super::channel::Channel;
use super::super::hidpp::Error;
use super::{Complex, Custom, Setting, at, choices, invalid, spec, word};
use famulus_model::Kind;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const CHANGE_HOST: u16 = 0x1814;
const HOSTS_INFO: u16 = 0x1815;
const MULTIPLATFORM: u16 = 0x4531;
const MKEYS: u16 = 0x8020;
const KEYBOARD_DISABLE_KEYS: u16 = 0x4521;
const HAPTIC: u16 = 0x19B0;
const FORCE_SENSING_BUTTON: u16 = 0x19C0;
const ANALOG_BUTTONS: u16 = 0x1B0C;

pub(super) const CLASSES: &[Complex] = &[
    complex("ChangeHost", CHANGE_HOST, change_host),
    complex("Multiplatform", MULTIPLATFORM, multiplatform),
    complex("MKeyLEDs", MKEYS, m_key_leds),
    complex("DisableKeyboardKeys", KEYBOARD_DISABLE_KEYS, disable_keys),
    complex("HapticLevel", HAPTIC, haptic_level),
    complex("PlayHapticWaveForm", HAPTIC, haptic_play),
    complex("ForceSensing", FORCE_SENSING_BUTTON, force_sensing),
    complex("AnalogButtonTuning", ANALOG_BUTTONS, analog_buttons),
];

const fn complex(
    class: &'static str,
    feature: u16,
    build: fn(&mut dyn Channel, &str) -> Result<Vec<Setting>, Error>,
) -> Complex {
    Complex {
        class,
        feature,
        min_version: 0,
        build,
    }
}

/// A value's item for `key`, in a `[[key, item], …]` map.
fn item(value: &Value, key: i64) -> Option<&Value> {
    value.as_array()?.iter().find_map(|pair| {
        let pair = pair.as_array()?;
        (pair.first()?.as_i64()? == key).then(|| pair.get(1))?
    })
}

/// `ChoicesValidator`, for choices a device gives: one byte, read after
/// `skip` bytes, written after `prefix`.
struct Pick {
    name: &'static str,
    feature: u16,
    /// The function that reads it, and how many bytes come first.
    read: Option<(u8, usize)>,
    write: u8,
    prefix: &'static [u8],
    choices: Vec<i64>,
    /// Sent without waiting for a reply.
    no_reply: bool,
}

impl Pick {
    fn setting(
        self,
        class: &'static str,
        label: &str,
        description: &str,
        labels: &[(i64, String)],
    ) -> Setting {
        let mut spec = spec(self.name, label, description, Kind::Choice)
            .choices(choices(labels.iter().map(|(v, l)| (*v, l.as_str()))));
        if self.read.is_none() {
            spec = spec.write_only();
        }
        Setting::custom(class, spec, self)
    }
}

impl Custom for Pick {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let Some((function, skip)) = self.read else {
            return Err(Error::Invalid(format!("{} can't be read", self.name)));
        };
        let value = i64::from(at(&ch.feature(self.feature, function, &[])?, skip));
        if !self.choices.contains(&value) {
            return Err(Error::Invalid(format!(
                "the device holds {value} for {}, which isn't one of its choices",
                self.name
            )));
        }
        Ok(value.into())
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let choice = value
            .as_i64()
            .filter(|v| self.choices.contains(v))
            .ok_or_else(|| invalid(self.name, value))?;
        let data = [self.prefix, &[choice as u8]].concat();
        if self.no_reply {
            ch.send(self.feature, self.write, &data)
        } else {
            ch.feature(self.feature, self.write, &data).map(drop)
        }
    }

    fn reads_back(&self) -> bool {
        !self.no_reply
    }
}

/// `get_host_names`, without its write: each host's name, if the device
/// can tell them.
fn host_names(ch: &mut dyn Channel) -> Result<BTreeMap<u8, String>, Error> {
    let mut names = BTreeMap::new();
    if !ch.table().has(HOSTS_INFO) {
        return Ok(names);
    }
    let state = ch.feature(HOSTS_INFO, 0, &[])?;
    if at(&state, 0) & 0x01 == 0 {
        return Ok(names);
    }
    for host in 0..at(&state, 2) {
        let info = ch.feature(HOSTS_INFO, 1, &[host])?;
        let length = at(&info, 4);
        let mut name = String::new();
        let mut remaining = length;
        while remaining > 0 {
            let piece = ch.feature(HOSTS_INFO, 3, &[host, length - remaining])?;
            if piece.is_empty() {
                break;
            }
            let end = (2 + usize::from(remaining.min(14))).min(piece.len());
            let text = std::str::from_utf8(&piece[2.min(end)..end])
                .map_err(|_| Error::Invalid(format!("host {host}'s name isn't UTF-8")))?;
            name.push_str(text);
            remaining = remaining.saturating_sub(14);
        }
        names.insert(host, name);
    }
    Ok(names)
}

/// `ChangeHost`: the hosts, by number from 1, with their names where
/// known. The current one is this computer, if the device names it not.
fn change_host(ch: &mut dyn Channel, host: &str) -> Result<Vec<Setting>, Error> {
    let info = ch.feature(CHANGE_HOST, 0, &[])?;
    let (count, current) = (at(&info, 0), at(&info, 1));
    let mut names = host_names(ch)?;
    if names.get(&current).is_none_or(String::is_empty) {
        names.insert(current, host.split('.').next().unwrap_or("").to_string());
    }
    let labels: Vec<(i64, String)> = (0..count)
        .map(|h| {
            let label = match names.get(&h).map(String::as_str) {
                Some(name) if !name.is_empty() => format!("{}:{name}", h + 1),
                _ => (h + 1).to_string(),
            };
            (i64::from(h), label)
        })
        .collect();
    if labels.len() < 2 {
        return Ok(Vec::new());
    }
    let pick = Pick {
        name: "change-host",
        feature: CHANGE_HOST,
        read: Some((0, 1)),
        write: 1,
        prefix: &[],
        choices: labels.iter().map(|(v, _)| *v).collect(),
        no_reply: true,
    };
    Ok(vec![pick.setting(
        "ChangeHost",
        "Change Host",
        "Switch connection to a different host",
        &labels,
    )])
}

/// `Multiplatform`'s operating systems, in the order it names platforms
/// by them.
const OSS: &[(&str, u16)] = &[
    ("Linux", 0x0400),
    ("MacOS", 0x2000),
    ("Windows", 0x0100),
    ("iOS", 0x4000),
    ("Android", 0x1000),
    ("WebOS", 0x8000),
    ("Chrome", 0x0800),
    ("WinEmb", 0x0200),
    ("Tizen", 0x0001),
];

fn os_version(version: u16) -> String {
    match version {
        0 => String::new(),
        v if v & 0xFF != 0 => format!("{}.{}", v >> 8, v & 0xFF),
        v => (v >> 8).to_string(),
    }
}

fn os_versions(low: u16, high: u16) -> String {
    if low == 0 && high == 0 {
        String::new()
    } else {
        format!(" {}-{}", os_version(low), os_version(high))
    }
}

/// `Multiplatform`: each platform the device can switch to, named by the
/// first operating system it's for.
fn multiplatform(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let infos = ch.feature(MULTIPLATFORM, 0, &[])?;
    if infos.is_empty() {
        return Err(Error::Invalid("no platform count".into()));
    }
    // It can't be set.
    if at(&infos, 0) & 0x02 == 0 {
        return Ok(Vec::new());
    }
    let mut descriptors = Vec::new();
    for index in 0..at(&infos, 2) {
        let d = ch.feature(MULTIPLATFORM, 1, &[index])?;
        let half = |i| word(&d, i) as u16;
        descriptors.push((i64::from(at(&d, 0)), half(2), half(4), half(6)));
    }
    let mut labels: Vec<(i64, String)> = Vec::new();
    for (name, bit) in OSS {
        for &(platform, os_bits, low, high) in &descriptors {
            let os = format!("{name}{}", os_versions(low, high));
            let known = labels
                .iter()
                .any(|(v, l)| *v == platform || l.eq_ignore_ascii_case(&os));
            if bit & os_bits != 0 && !known {
                labels.push((platform, os));
            }
        }
    }
    labels.sort_by_key(|(v, _)| *v);
    if labels.len() < 2 {
        return Ok(Vec::new());
    }
    let pick = Pick {
        name: "multiplatform",
        feature: MULTIPLATFORM,
        read: Some((0, 6)),
        write: 3,
        prefix: &[0xFF],
        choices: labels.iter().map(|(v, _)| *v).collect(),
        no_reply: false,
    };
    Ok(vec![pick.setting(
        "Multiplatform",
        "Set OS",
        "Change keys to match OS.",
        &labels,
    )])
}

/// `BitFieldValidator`: a toggle per key, each key its own bit.
struct Toggles {
    name: &'static str,
    feature: u16,
    /// `None`: it can't be read, and Solaar takes every key to be off.
    read: Option<u8>,
    write: u8,
    keys: Vec<i64>,
    bytes: usize,
}

const ON_OFF: [(bool, &str); 2] = [(true, "On"), (false, "Off")];

impl Toggles {
    fn new(name: &'static str, feature: u16, read: Option<u8>, write: u8, keys: Vec<i64>) -> Self {
        let bits = keys
            .iter()
            .map(|k| 64 - k.leading_zeros())
            .max()
            .unwrap_or(0);
        Self {
            name,
            feature,
            read,
            write,
            bytes: bits.div_ceil(8) as usize,
            keys,
        }
    }

    fn setting(
        self,
        class: &'static str,
        label: &str,
        description: &str,
        labels: Vec<String>,
    ) -> Setting {
        let keys = self.keys.iter().map(|k| json!(k)).zip(labels).collect();
        let on_off = ON_OFF
            .iter()
            .map(|(v, l)| famulus_model::Choice(json!(v), (*l).into()))
            .collect();
        let mut spec = spec(self.name, label, description, Kind::ChoiceMap)
            .keys(keys)
            .choices(on_off);
        if self.read.is_none() {
            spec = spec.write_only();
        }
        Setting::custom(class, spec, self)
    }
}

impl Custom for Toggles {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let reply = match self.read {
            Some(function) => ch.feature(self.feature, function, &[])?,
            None => vec![0x00],
        };
        let bits = (0..self.bytes).fold(0i64, |n, i| (n << 8) | i64::from(at(&reply, i)));
        Ok(self
            .keys
            .iter()
            .map(|k| json!([k, bits & k != 0]))
            .collect())
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let mut bits = 0i64;
        for key in &self.keys {
            let on = item(value, *key)
                .and_then(Value::as_bool)
                .ok_or_else(|| invalid(self.name, value))?;
            if on {
                bits |= key;
            }
        }
        let data = bits.to_be_bytes()[8 - self.bytes..].to_vec();
        ch.feature(self.feature, self.write, &data).map(drop)
    }
}

/// `MKeyLEDs`: a light for each M key. It can't be read.
fn m_key_leds(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let count = at(&ch.feature(MKEYS, 0, &[])?, 0);
    if count > 8 {
        return Err(Error::Invalid(format!("{count} M keys")));
    }
    if count == 0 {
        return Ok(Vec::new());
    }
    let keys = (0..count).map(|i| 1 << i).collect();
    let labels = (1..=count).map(|i| format!("M{i}")).collect();
    Ok(vec![
        Toggles::new("m-key-leds", MKEYS, None, 1, keys).setting(
            "MKeyLEDs",
            "M-Key LEDs",
            "Control the M-Key LEDs. May need Onboard Profiles set to Disable to be effective. \
         May need G Keys diverted to be effective.",
            labels,
        ),
    ])
}

/// Solaar's `DISABLE` names, by bit.
fn disable_name(bit: i64) -> String {
    match bit {
        0x01 => "Caps Lock".into(),
        0x02 => "Num Lock".into(),
        0x04 => "Scroll Lock".into(),
        0x08 => "Insert".into(),
        0x10 => "Win".into(),
        _ => format!("unknown:{bit:02X}"),
    }
}

/// `DisableKeyboardKeys`: the keys the device can disable.
fn disable_keys(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let mask = i64::from(at(&ch.feature(KEYBOARD_DISABLE_KEYS, 0, &[])?, 0));
    let keys: Vec<i64> = (0..8).map(|i| 1 << i).filter(|k| mask & k != 0).collect();
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let labels = keys.iter().map(|k| disable_name(*k)).collect();
    let toggles = Toggles::new(
        "disable-keyboard-keys",
        KEYBOARD_DISABLE_KEYS,
        Some(1),
        2,
        keys,
    );
    Ok(vec![toggles.setting(
        "DisableKeyboardKeys",
        "Disable keys",
        "Disable specific keyboard keys.",
        labels,
    )])
}

/// `HapticLevel`: four levels and off, or any level to 100.
struct Haptic {
    levels: bool,
}

const HAPTIC_LEVELS: &[(i64, &str)] = &[
    (0, "Off"),
    (25, "Low"),
    (50, "Medium"),
    (75, "High"),
    (100, "Maximum"),
];

fn haptic_level(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let response = ch.feature(HAPTIC, 1, &[])?;
    if response.is_empty() {
        return Ok(Vec::new());
    }
    let levels = at(&response, 2) & 0x01 != 0;
    let label = "Haptic Feedback Level";
    let text = "Change power of haptic feedback.  (Zero to turn off.)";
    let spec = if levels {
        spec("haptic-level", label, text, Kind::Choice)
            .choices(choices(HAPTIC_LEVELS.iter().copied()))
    } else {
        spec("haptic-level", label, text, Kind::Range).range(0, 100, 1)
    };
    Ok(vec![Setting::custom(
        "HapticLevel",
        spec,
        Haptic { levels },
    )])
}

impl Haptic {
    fn allowed(&self, level: i64) -> bool {
        if self.levels {
            HAPTIC_LEVELS.iter().any(|(v, _)| *v == level)
        } else {
            (0..=100).contains(&level)
        }
    }

    /// Off reads as 0.
    fn current(&self, ch: &mut dyn Channel) -> Result<i64, Error> {
        let reply = ch.feature(HAPTIC, 1, &[])?;
        let level = if at(&reply, 0) & 0x01 == 0 {
            0
        } else {
            i64::from(at(&reply, 1))
        };
        if !self.allowed(level) {
            return Err(Error::Invalid(format!(
                "the device holds haptic level {level}, which isn't one it offers"
            )));
        }
        Ok(level)
    }
}

impl Custom for Haptic {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        self.current(ch).map(Value::from)
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let level = value
            .as_i64()
            .filter(|l| self.allowed(*l))
            .ok_or_else(|| invalid("haptic-level", value))?;
        // A range is read first, and not written if it holds the level.
        if !self.levels && self.current(ch)? == level {
            return Ok(());
        }
        // Off is written disabled, at half.
        let data = if level == 0 {
            [0x00, 0x32]
        } else {
            [0x01, level as u8]
        };
        ch.feature(HAPTIC, 2, &data).map(drop)
    }
}

/// Solaar's `HapticWaveForms`.
const WAVEFORMS: &[(i64, &str)] = &[
    (0x00, "SHARP STATE CHANGE"),
    (0x01, "DAMP STATE CHANGE"),
    (0x02, "SHARP COLLISION"),
    (0x03, "DAMP COLLISION"),
    (0x04, "SUBTLE COLLISION"),
    (0x05, "HAPPY ALERT"),
    (0x06, "ANGRY ALERT"),
    (0x07, "COMPLETED"),
    (0x08, "SQUARE"),
    (0x09, "WAVE"),
    (0x0A, "FIREWORK"),
    (0x0B, "MAD"),
    (0x0C, "KNOCK"),
    (0x0D, "JINGLE"),
    (0x0E, "RINGING"),
    (0x1B, "WHISPER COLLISION"),
];

/// `PlayHapticWaveForm`: the waveforms the device can play. Nothing to read.
fn haptic_play(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let response = ch.feature(HAPTIC, 0, &[])?;
    if response.is_empty() {
        return Err(Error::Invalid("no waveforms".into()));
    }
    let bits = (4..8).fold(0i64, |n, i| (n << 8) | i64::from(at(&response, i)));
    let labels: Vec<(i64, String)> = WAVEFORMS
        .iter()
        .filter(|(w, _)| bits >> w & 1 != 0)
        .map(|(w, l)| (*w, (*l).to_string()))
        .collect();
    if labels.len() < 2 {
        return Ok(Vec::new());
    }
    let pick = Pick {
        name: "haptic-play",
        feature: HAPTIC,
        read: None,
        write: 4,
        prefix: &[],
        choices: labels.iter().map(|(v, _)| *v).collect(),
        no_reply: false,
    };
    Ok(vec![pick.setting(
        "PlayHapticWaveForm",
        "Play Haptic Waveform",
        "Tell device to play a haptic waveform.",
        &labels,
    )])
}

/// One force-sensing button: its number and the force it can be set to.
struct ForceButton {
    number: u8,
    min: i64,
    max: i64,
}

/// `ForceSensingButton.create`: the button's limits, then the force it
/// needs now.
fn force_button(ch: &mut dyn Channel, number: u8) -> Result<(i64, i64, i64), Error> {
    let data = ch.feature(FORCE_SENSING_BUTTON, 1, &[number])?;
    let current = ch.feature(FORCE_SENSING_BUTTON, 2, &[number])?;
    Ok((word(&data, 6), word(&data, 4), word(&current, 0)))
}

/// `ForceSensing`: a range per button, or one for a single button.
fn force_sensing(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let count = ch.feature(FORCE_SENSING_BUTTON, 0, &[])?;
    let count = at(&count, 0);
    let text = "Change the force required to activate button.";
    let mut built = Vec::new();
    for number in 0..count {
        let (min, max, _) = force_button(ch, number)?;
        let (id, label) = if count == 1 {
            ("force-sensing".into(), "Force Sensing Button".into())
        } else {
            (
                format!("force-sensing-{number}"),
                format!("Force Sensing Button {}", number + 1),
            )
        };
        let spec = spec(&id, &label, text, Kind::Range).range(min, max, 1);
        let button = ForceButton { number, min, max };
        built.push(Setting::custom("ForceSensing", spec, button));
    }
    Ok(built)
}

impl Custom for ForceButton {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let (_, _, current) = force_button(ch, self.number)?;
        Ok(current.into())
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let force = value
            .as_i64()
            .filter(|f| (self.min..=self.max).contains(f))
            .ok_or_else(|| invalid("force-sensing", value))?;
        let [hi, lo] = (force as u16).to_be_bytes();
        ch.feature(FORCE_SENSING_BUTTON, 3, &[self.number, hi, lo])
            .map(drop)
    }
}

/// What part of an analog button a setting tunes: its byte in the
/// button's state, and Solaar's value when there's no state to read.
#[derive(Clone, Copy)]
enum Tuning {
    Actuation,
    RapidTrigger,
    Haptics,
}

impl Tuning {
    fn byte(self) -> usize {
        match self {
            Tuning::Actuation => 1,
            Tuning::RapidTrigger => 2,
            Tuning::Haptics => 3,
        }
    }

    fn default(self) -> i64 {
        match self {
            Tuning::Actuation => 5,
            Tuning::RapidTrigger | Tuning::Haptics => 3,
        }
    }
}

/// One of an analog button's three tunings, a range.
struct Analog {
    button: u8,
    tuning: Tuning,
    min: i64,
    max: i64,
}

/// `AnalogButtonTuning`: the left and right buttons' actuation point,
/// rapid trigger and click haptics.
fn analog_buttons(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let caps = ch.feature(ANALOG_BUTTONS, 0, &[])?;
    if caps.len() < 5 {
        return Ok(Vec::new());
    }
    // It counts three; only the left and right are the user's.
    let count = caps[1].min(2);
    let max = |byte: u8, default| {
        if byte > 0 {
            i64::from(byte >> 2)
        } else {
            default
        }
    };
    let (actuation, rapid, haptics) = (max(caps[2], 10), max(caps[3], 5), max(caps[4], 5));
    let mut built = Vec::new();
    for button in 0..count {
        let name = ["Left Button", "Right Button"][usize::from(button)];
        let parts = [
            (
                Tuning::Actuation,
                format!("actuation-{button}"),
                format!("{name} Actuation Point"),
                format!("Actuation point depth (1=shallow, {actuation}=deep)."),
                1,
                actuation,
            ),
            (
                Tuning::RapidTrigger,
                format!("rapid-trigger-{button}"),
                format!("{name} Rapid Trigger"),
                format!("Rapid trigger sensitivity (1..{rapid})."),
                1,
                rapid,
            ),
            (
                Tuning::Haptics,
                format!("haptics-{button}"),
                format!("{name} Click Haptics"),
                format!("Click haptic feedback intensity (0=off, {haptics}=max)."),
                0,
                haptics,
            ),
        ];
        for (tuning, part, label, text, min, max) in parts {
            let id = format!("analog-button-tuning_{part}");
            let spec = spec(&id, &label, &text, Kind::Range).range(min, max, 1);
            let analog = Analog {
                button,
                tuning,
                min,
                max,
            };
            built.push(Setting::custom("AnalogButtonTuning", spec, analog));
        }
    }
    Ok(built)
}

impl Analog {
    fn state(&self, ch: &mut dyn Channel) -> Result<Vec<u8>, Error> {
        ch.feature(ANALOG_BUTTONS, 2, &[self.button])
    }

    fn current(&self, ch: &mut dyn Channel) -> Result<i64, Error> {
        let state = self.state(ch)?;
        let value = if state.is_empty() {
            self.tuning.default()
        } else {
            i64::from(at(&state, self.tuning.byte()) >> 2)
        };
        if !(self.min..=self.max).contains(&value) {
            return Err(Error::Invalid(format!(
                "the device holds {value}, outside {} to {}",
                self.min, self.max
            )));
        }
        Ok(value)
    }
}

impl Custom for Analog {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        self.current(ch).map(Value::from)
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let wanted = value
            .as_i64()
            .filter(|v| (self.min..=self.max).contains(v))
            .ok_or_else(|| invalid("analog-button-tuning", value))?;
        if self.current(ch)? == wanted {
            return Ok(());
        }
        // The other tunings are written back as they are; rapid trigger
        // keeps the device's own flag.
        let state = self.state(ch)?;
        if state.is_empty() {
            return Err(Error::Invalid("the button's state is empty".into()));
        }
        let mut data = [self.button, at(&state, 1), at(&state, 2), at(&state, 3)];
        let wire = ((wanted as u8) & 0x3F) << 2;
        let byte = self.tuning.byte();
        data[byte] = match self.tuning {
            Tuning::RapidTrigger => wire | (at(&state, 2) & 0x01),
            Tuning::Actuation | Tuning::Haptics => wire,
        };
        ch.feature(ANALOG_BUTTONS, 1, &data).map(drop)
    }
}
