// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings: Solaar's setting classes, built for a device, read and written.
//!
//! Ported from Solaar 1.1.20: logitech_receiver/settings.py (`Setting`,
//! `FeatureRW`, `RegisterRW`), settings_validator.py (`BooleanValidator`,
//! `ChoicesValidator`, `RangeValidator`) and settings_templates.py
//! (`check_feature`, `check_feature_settings`, and the setting classes).
//! Solaar: Copyright (C) 2012-2013 Daniel Pavel, and contributors;
//! GPL-2.0-or-later.

pub mod solaar;
mod table;

use super::channel::Channel;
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
    state: State,
}

impl Setting {
    fn from_row(state: State) -> Self {
        let row = state.row;
        let kind = match row.codec {
            Codec::Toggle { .. } => Kind::Toggle,
            Codec::Choice { .. } => Kind::Choice,
            Codec::Range { .. } => Kind::Range,
        };
        let mut spec = SettingSpec::new(row.name, row.label, kind, group(row.name))
            .description(row.description)
            .persistence(persistence(row.name));
        match row.codec {
            Codec::Choice { choices, .. } => {
                spec = spec.choices(
                    choices
                        .iter()
                        .map(|(value, label)| Choice(json!(value), (*label).into()))
                        .collect(),
                );
            }
            Codec::Range { min, max, .. } => spec = spec.range(min, max, 1),
            Codec::Toggle { .. } => {}
        }
        if let Some(role) = role(row.name) {
            spec = spec.role(role);
        }
        if !state.readable() {
            spec = spec.write_only();
        }
        Self {
            class: row.class,
            spec,
            state,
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
        self.state.read(ch)
    }

    /// Writes `value` as Solaar does: nothing is sent when the device
    /// already holds it, as far as a read before the write shows.
    pub fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        self.state.write(ch, value)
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
pub fn build(
    ch: &mut dyn Channel,
    hidpp10: bool,
    registers: &[&str],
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
        let Some(row) = table::row(class.class) else {
            continue;
        };
        let At::Feature { id, .. } = row.at else {
            continue;
        };
        if !ch.table().get(id).is_some_and(|f| f.flags & INTERNAL == 0) {
            continue;
        }
        match table::builds(ch, row) {
            Ok(true) => built.push(Setting::from_row(State::new(row))),
            Ok(false) => {}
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
        .map(|s| s.state.row);
    for setting in &mut built {
        if setting.state.row.quirk == table::Quirk::Torque {
            setting.state.ratchet = ratchet;
        }
    }
    Ok(built)
}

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
        "rgb_idle_timeout",
        "rgb_sleep_timeout",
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
