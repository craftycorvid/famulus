// SPDX-License-Identifier: GPL-3.0-or-later
//! What a HID++ 2.0 device is: its feature table (root and feature set), its
//! name and kind (0x0005) and its firmware (0x0003).
//!
//! Ported from Solaar 1.1.20, logitech_receiver/hidpp20.py (`FeaturesArray`,
//! `get_name`, `get_kind`, `get_firmware`). Solaar: Copyright (C) 2012-2013
//! Daniel Pavel, and contributors; GPL-2.0-or-later.

use super::channel::Channel;
use super::hidpp::Error;
use famulus_devicedb::logitech::DeviceType;
use famulus_model::DeviceKind;

pub const DEVICE_FW_VERSION: u16 = 0x0003;
pub const DEVICE_NAME: u16 = 0x0005;

/// One layer of a device's firmware.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Firmware {
    pub kind: FirmwareKind,
    pub name: String,
    pub version: String,
    pub extras: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirmwareKind {
    Firmware,
    Bootloader,
    Hardware,
    Other,
}

/// Reads the feature table into the channel's: the feature set's index from
/// the root, its count, then every feature by index.
pub fn feature_table(ch: &mut dyn Channel) -> Result<(), Error> {
    let _ = ch;
    todo!("m1-logitech: discovery")
}

/// The name the device reports, if it has feature 0x0005.
pub fn name(ch: &mut dyn Channel) -> Result<Option<String>, Error> {
    let _ = ch;
    todo!("m1-logitech: discovery")
}

/// The kind the device reports, by Solaar's name, if it has feature 0x0005
/// and the kind is one HID++ 2.0 names.
pub fn kind(ch: &mut dyn Channel) -> Result<Option<&'static str>, Error> {
    let _ = ch;
    todo!("m1-logitech: discovery")
}

/// Every firmware layer, if the device has feature 0x0003.
pub fn firmware(ch: &mut dyn Channel) -> Result<Vec<Firmware>, Error> {
    let _ = ch;
    todo!("m1-logitech: discovery")
}

/// A device's key: its model name, without a leading "Logitech ", in
/// lowercase, with every run of other characters than a–z and 0–9 one `-`.
pub fn slug(name: &str) -> String {
    let _ = name;
    todo!("m1-logitech: keys")
}

/// What Famulus calls a kind of device, by Solaar's name for it.
pub fn device_kind(solaar: &str) -> DeviceKind {
    let _ = solaar;
    todo!("m1-logitech: kinds")
}

/// What Famulus calls a descriptor's kind of device.
pub fn descriptor_kind(kind: DeviceType) -> DeviceKind {
    let _ = kind;
    todo!("m1-logitech: kinds")
}
