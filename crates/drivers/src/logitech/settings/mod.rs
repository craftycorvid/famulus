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

use super::channel::Channel;
use super::hidpp::Error;
use famulus_model::SettingSpec;
use serde_json::Value;

/// A setting built for a device.
pub struct Setting {
    class: &'static str,
    spec: SettingSpec,
}

impl Setting {
    /// The Solaar class it was built from.
    pub fn class(&self) -> &'static str {
        self.class
    }

    pub fn spec(&self) -> &SettingSpec {
        &self.spec
    }

    /// Reads its value from the device.
    pub fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let _ = ch;
        todo!("m1-logitech: settings")
    }

    /// Writes `value` as Solaar does: nothing is sent when the device
    /// already holds it, as far as a read before the write shows.
    pub fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let _ = (ch, value);
        todo!("m1-logitech: settings")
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
    let _ = (ch, hidpp10, registers);
    todo!("m1-logitech: settings")
}
