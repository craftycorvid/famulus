// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings: Solaar's setting classes, built for a device, read and written.
//!
//! Ported from Solaar 1.1.20: logitech_receiver/settings.py (`Setting`,
//! `FeatureRW`, `RegisterRW`), settings_validator.py (`BooleanValidator`,
//! `ChoicesValidator`, `RangeValidator`) and settings_templates.py
//! (`check_feature`, `check_feature_settings`, and the setting classes).
//! Solaar: Copyright (C) 2012-2013 Daniel Pavel, and contributors;
//! GPL-2.0-or-later.

mod audio;
mod gestures;
mod input;
mod keys;
mod lighting;
mod performance;
pub mod solaar;
mod table;
mod zones;

use super::channel::{Channel, FeatureTable};
use super::hidpp::{self, Error};
use famulus_model::{Choice, Group, Kind, Persistence, SettingSpec};
use serde_json::{Value, json};
use solaar::Status;
use table::{At, Codec, State};

/// The feature flag that hides a feature from settings.
const INTERNAL: u8 = 0x20;

/// A setting built for a device.
pub struct Setting {
    class: &'static str,
    spec: SettingSpec,
    imp: Imp,
}

/// How a setting reads and writes the device.
enum Imp {
    Row(State),
    Custom(Box<dyn Custom>),
}

/// A setting class with code of its own.
trait Custom: Send {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error>;
    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error>;
    /// Whether a write is read back: not if the device leaves without
    /// answering it.
    fn reads_back(&self) -> bool {
        true
    }
}

/// A class built by code of its own: its feature, the version it needs,
/// and its build step, given this computer's name. That gives no setting
/// when the device has nothing to offer, and more than one where Famulus
/// splits Solaar's setting, or Solaar builds several.
struct Complex {
    class: &'static str,
    feature: u16,
    min_version: u8,
    build: fn(&mut dyn Channel, &str) -> Result<Vec<Setting>, Error>,
}

/// The classes with code of their own.
const COMPLEX: &[&[Complex]] = &[
    performance::CLASSES,
    audio::CLASSES,
    input::CLASSES,
    keys::CLASSES,
    gestures::CLASSES,
    lighting::CLASSES,
    zones::CLASSES,
];

fn complex(class: &str) -> Option<&'static Complex> {
    COMPLEX
        .iter()
        .flat_map(|c| c.iter())
        .find(|c| c.class == class)
}

/// A spec with Solaar's name, label and description, and Famulus's group,
/// role and persistence for it.
fn spec(name: &str, label: &str, description: &str, kind: Kind) -> SettingSpec {
    let mut spec = SettingSpec::new(name, label, kind, group(name))
        .description(description)
        .persistence(persistence(name));
    if let Some(role) = role(name) {
        spec = spec.role(role);
    }
    spec
}

/// A byte of `data`, or 0 past its end.
fn at(data: &[u8], i: usize) -> u8 {
    data.get(i).copied().unwrap_or(0)
}

/// Two big-endian bytes of `data` from `i`.
fn word(data: &[u8], i: usize) -> i64 {
    i64::from(u16::from_be_bytes([at(data, i), at(data, i + 1)]))
}

fn invalid(name: &str, value: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("{value} isn't a value of {name}"))
}

/// A value's item for `key`, in a `[[key, item], …]` map.
fn item<'a>(value: &'a Value, key: &Value) -> Option<&'a Value> {
    value.as_array()?.iter().find_map(|pair| {
        let pair = pair.as_array()?;
        (pair.first()? == key).then(|| pair.get(1))?
    })
}

/// A map of toggles' choices, shared by every key.
fn on_off() -> Vec<Choice> {
    [(true, "On"), (false, "Off")]
        .into_iter()
        .map(|(value, label)| Choice(json!(value), label.into()))
        .collect()
}

/// `[value, label]` choices.
fn choices<'a>(pairs: impl IntoIterator<Item = (i64, &'a str)>) -> Vec<Choice> {
    pairs
        .into_iter()
        .map(|(value, label)| Choice(json!(value), label.into()))
        .collect()
}

impl Setting {
    fn custom(class: &'static str, spec: SettingSpec, imp: impl Custom + 'static) -> Self {
        Self {
            class,
            spec,
            imp: Imp::Custom(Box::new(imp)),
        }
    }

    fn from_row(state: State) -> Self {
        let row = state.row;
        let kind = match row.codec {
            Codec::Toggle { .. } => Kind::Toggle,
            Codec::Choice { .. } => Kind::Choice,
            Codec::Range { .. } => Kind::Range,
        };
        let mut spec = spec(row.name, row.label, row.description, kind);
        match row.codec {
            Codec::Choice { choices: list, .. } => {
                spec = spec.choices(choices(list.iter().copied()));
            }
            Codec::Range { min, max, .. } => spec = spec.range(min, max, 1),
            Codec::Toggle { .. } => {}
        }
        if !state.readable() {
            spec = spec.write_only();
        }
        Self {
            class: row.class,
            spec,
            imp: Imp::Row(state),
        }
    }

    /// The Solaar class it was built from.
    pub fn class(&self) -> &'static str {
        self.class
    }

    pub fn spec(&self) -> &SettingSpec {
        &self.spec
    }

    /// Reads its value from the device.
    pub fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        match &mut self.imp {
            Imp::Row(state) => state.read(ch),
            Imp::Custom(imp) => imp.read(ch),
        }
    }

    /// Writes `value` as Solaar does: nothing is sent when the device
    /// already holds it, as far as a read before the write shows.
    pub fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        match &mut self.imp {
            Imp::Row(state) => state.write(ch, value),
            Imp::Custom(imp) => imp.write(ch, value),
        }
    }

    /// Whether a write to it is read back: if it's readable, and the device
    /// stays to answer.
    pub fn reads_back(&self) -> bool {
        self.spec.readable
            && match &self.imp {
                Imp::Row(_) => true,
                Imp::Custom(imp) => imp.reads_back(),
            }
    }

    fn row(&self) -> Option<&State> {
        match &self.imp {
            Imp::Row(state) => Some(state),
            Imp::Custom(_) => None,
        }
    }
}

/// A device's settings, as Solaar builds them.
///
/// HID++ 2.0: every ported class whose feature the device has, unless its
/// table marks the feature internal, in Solaar's order, and only the first
/// of each name. A class whose build is refused is skipped; a Logitech
/// error stops it all, as Solaar takes the device to be gone.
///
/// HID++ 1.0: the register settings its descriptor names.
///
/// `host` is this computer's name, which labels the host it's on.
/// The HID++ 2.0 feature a class's settings come from.
fn feature_of(class: &str) -> Option<u16> {
    match (table::row(class), complex(class)) {
        (Some(row), _) => match row.at {
            At::Feature { id, .. } => Some(id),
            At::Register(_) => None,
        },
        (None, Some(complex)) => Some(complex.feature),
        (None, None) => None,
    }
}

/// The features in `table` that a ported class reads, but that gave none
/// of `settings`.
pub fn features_without_settings(table: &FeatureTable, settings: &[Setting]) -> Vec<u16> {
    let read = |id: u16| {
        solaar::CLASSES.iter().any(|class| {
            matches!(class.status, Status::Ported(_)) && feature_of(class.class) == Some(id)
        })
    };
    let gave: Vec<u16> = settings
        .iter()
        .filter_map(|s| feature_of(s.class()))
        .collect();
    table
        .iter()
        .map(|f| f.id)
        .filter(|&id| read(id) && !gave.contains(&id))
        .collect()
}

pub fn build(
    ch: &mut dyn Channel,
    hidpp10: bool,
    registers: &[&str],
    host: &str,
) -> Result<Vec<Setting>, Error> {
    if hidpp10 {
        return Ok(registers
            .iter()
            .filter_map(|name| table::register_row(name))
            .map(|row| Setting::from_row(State::new(row)))
            .collect());
    }
    let logitech_error = hidpp::hidpp20_error(0x05);
    let mut built: Vec<Setting> = Vec::new();
    for class in solaar::CLASSES {
        if !matches!(class.status, Status::Ported(_))
            || built.iter().any(|s| s.spec.id == class.name)
        {
            continue;
        }
        let (feature, min_version) = match (table::row(class.class), complex(class.class)) {
            (Some(row), _) => match row.at {
                At::Feature { id, version, .. } => (id, version),
                At::Register(_) => continue,
            },
            (None, Some(complex)) => (complex.feature, complex.min_version),
            (None, None) => continue,
        };
        if !ch
            .table()
            .get(feature)
            .is_some_and(|f| f.version >= min_version && f.flags & INTERNAL == 0)
        {
            continue;
        }
        let settings = match (table::row(class.class), complex(class.class)) {
            (Some(row), _) => table::builds(ch, row).map(|ok| {
                ok.then(|| Setting::from_row(State::new(row)))
                    .into_iter()
                    .collect()
            }),
            (None, Some(complex)) => (complex.build)(ch, host),
            (None, None) => unreachable!("checked above"),
        };
        match settings {
            Ok(settings) => built.extend(settings),
            Err(Error::Refused(name)) if name == logitech_error => {
                return Err(Error::Refused(name));
            }
            // Solaar ignores a class whose build goes wrong.
            Err(Error::Refused(_) | Error::Invalid(_)) => {}
            Err(e) => return Err(e),
        }
    }
    // The ratchet torque writes its ratchet's mode with it.
    let ratchet = built
        .iter()
        .find(|s| s.spec.id == "scroll-ratchet")
        .and_then(|s| s.row())
        .map(|state| state.row);
    for setting in &mut built {
        if let Imp::Row(state) = &mut setting.imp
            && state.row.quirk == table::Quirk::Torque
        {
            state.ratchet = ratchet;
        }
    }
    // An onboard profile holds DPI and report rate, so the host's are
    // refused while one is active.
    if built.iter().any(|s| s.spec.id == ONBOARD_PROFILES) {
        for setting in &mut built {
            if LOCKED_BY_ONBOARD.contains(&setting.spec.id.as_str()) {
                setting.spec = setting
                    .spec
                    .clone()
                    .locked_by(ONBOARD_PROFILES, vec![json!(0)]);
            }
        }
    }
    Ok(built)
}

const ONBOARD_PROFILES: &str = "onboard_profiles";
const LOCKED_BY_ONBOARD: &[&str] = &["dpi", "dpi_extended", "report_rate", "report_rate_extended"];

/// The prototype's group rules for Solaar's names (with `hires` added to
/// the input pattern).
fn group(name: &str) -> Group {
    const PERFORMANCE: &[&str] = &[
        "dpi",
        "dpi_extended",
        "dpi-old",
        "report_rate",
        "report_rate_extended",
        "pointer_speed",
        "speed-change",
        "onboard_profiles",
    ];
    const POWER: &[&str] = &[
        "adc_power_management",
        "headset-auto-sleep",
        "headset-eco-mode",
    ];
    const LIGHTING: &[&str] = &[
        "backlight",
        "led",
        "rgb",
        "brightness",
        "lighting",
        "signature",
        "onboard-effect",
    ];
    const AUDIO: &[&str] = &["sidetone", "equalizer", "headset-"];
    const INPUT: &[&str] = &[
        "scroll",
        "smart-shift",
        "thumb",
        "crown",
        "keys",
        "gkeys",
        "gesture",
        "fn-swap",
        "hand-detection",
        "force-sensing",
        "haptic",
        "analog",
        "hires",
    ];
    if PERFORMANCE.contains(&name) {
        Group::Performance
    } else if POWER.contains(&name) {
        Group::Power
    } else if LIGHTING.iter().any(|p| name.contains(p)) {
        Group::Lighting
    } else if AUDIO.iter().any(|p| name.starts_with(p)) {
        Group::Audio
    } else if INPUT.iter().any(|p| name.contains(p)) {
        Group::Input
    } else {
        Group::Other
    }
}

/// What a setting means, for quick controls and profiles.
fn role(name: &str) -> Option<&'static str> {
    Some(match name {
        "dpi" | "dpi_extended" | "dpi-old" => "dpi",
        "report_rate" | "report_rate_extended" => "polling_rate",
        "onboard_profiles" => "onboard_profiles",
        "sidetone" => "sidetone",
        "equalizer" => "equalizer",
        "adc_power_management" => "sleep_timer",
        _ if name.starts_with("led_zone_") => "lighting",
        _ => return None,
    })
}

/// Every setting is the host's to keep, but those that would switch the
/// device to another host or play a waveform each time they're re-applied.
fn persistence(name: &str) -> Persistence {
    match name {
        "change-host" | "haptic-play" => Persistence::Volatile,
        _ => Persistence::Host,
    }
}
