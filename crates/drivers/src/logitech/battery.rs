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

use super::channel::{Channel, FeatureTable};
use super::hidpp::Error;
use famulus_model::Battery;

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

/// The battery feature the device reads from, if any: the first it has, in
/// Solaar's order.
pub fn source(table: &FeatureTable) -> Option<u16> {
    let _ = table;
    todo!("m1-logitech: battery")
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
    let _ = (ch, hidpp10, registers);
    todo!("m1-logitech: battery")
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
    let _ = (ch, feature, address, data);
    todo!("m1-logitech: battery")
}

/// What a HID++ 1.0 battery notification (sub-ID `0x07` or `0x0D`) says.
pub fn register_notification(sub_id: u8, address: u8, data: &[u8]) -> Option<Event> {
    let _ = (sub_id, address, data);
    todo!("m1-logitech: battery")
}

/// A reading without a level keeps the last one, as Solaar does.
pub fn keep_level(previous: Option<&Battery>, battery: Battery) -> Battery {
    let _ = previous;
    let _ = battery;
    todo!("m1-logitech: battery")
}
