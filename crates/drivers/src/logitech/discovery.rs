// SPDX-License-Identifier: GPL-3.0-or-later
//! What a HID++ 2.0 device is: its feature table (root and feature set), its
//! name and kind (0x0005) and its firmware (0x0003).
//!
//! Ported from Solaar 1.1.20, logitech_receiver/hidpp20.py (`FeaturesArray`,
//! `get_name`, `get_kind`, `get_firmware`). Solaar: Copyright (C) 2012-2013
//! Daniel Pavel, and contributors; GPL-2.0-or-later.

use super::channel::{Channel, FEATURE_SET, Feature, ROOT, soft};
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
    let found = ch.feature(ROOT, 0, &FEATURE_SET.to_be_bytes())?;
    let set = byte(&found, 0)?;
    if set == 0 {
        // No feature set: only the root is known.
        return Ok(());
    }
    let set_version = byte(&found, 2)?;
    ch.table_mut().insert(Feature {
        id: FEATURE_SET,
        index: set,
        flags: byte(&found, 1)?,
        version: set_version,
    });
    // The count leaves out the root.
    let count = u16::from(byte(&ch.feature(FEATURE_SET, 0, &[])?, 0)?) + 1;
    for index in 1..count {
        let index = index as u8;
        if index == set {
            continue;
        }
        let entry = ch.feature(FEATURE_SET, 1, &[index])?;
        let id = u16::from_be_bytes([byte(&entry, 0)?, byte(&entry, 1)?]);
        // A version 0 feature set reports no versions. The root does, as
        // Solaar's lookups by ID get them.
        let version = if set_version == 0 {
            byte(&ch.feature(ROOT, 0, &id.to_be_bytes())?, 2)?
        } else {
            byte(&entry, 3)?
        };
        ch.table_mut().insert(Feature {
            id,
            index,
            flags: byte(&entry, 2)?,
            version,
        });
    }
    Ok(())
}

/// A reply's byte, or an error for a reply too short to have it.
pub(crate) fn byte(reply: &[u8], at: usize) -> Result<u8, Error> {
    reply
        .get(at)
        .copied()
        .ok_or_else(|| Error::Refused(format!("a reply too short: {} bytes", reply.len())))
}

/// The name the device reports, if it has feature 0x0005.
pub fn name(ch: &mut dyn Channel) -> Result<Option<String>, Error> {
    if !ch.table().has(DEVICE_NAME) {
        return Ok(None);
    }
    let length = usize::from(byte(&ch.feature(DEVICE_NAME, 0, &[])?, 0)?);
    let mut name = Vec::with_capacity(length);
    while name.len() < length {
        let fragment = ch.feature(DEVICE_NAME, 1, &[name.len() as u8])?;
        if fragment.is_empty() {
            return Err(Error::Refused("an empty part of the name".into()));
        }
        let take = fragment.len().min(length - name.len());
        name.extend_from_slice(&fragment[..take]);
    }
    Ok(Some(String::from_utf8_lossy(&name).into_owned()))
}

/// The kind the device reports, by Solaar's name, if it has feature 0x0005
/// and the kind is one HID++ 2.0 names.
pub fn kind(ch: &mut dyn Channel) -> Result<Option<&'static str>, Error> {
    if !ch.table().has(DEVICE_NAME) {
        return Ok(None);
    }
    let code = byte(&ch.feature(DEVICE_NAME, 2, &[])?, 0)?;
    Ok(KINDS.get(usize::from(code)).copied())
}

/// HID++ 2.0's device kinds, by Solaar's names (hidpp20_constants.DEVICE_KIND).
const KINDS: [&str; 8] = [
    "keyboard",
    "remote control",
    "numpad",
    "mouse",
    "touchpad",
    "trackball",
    "presenter",
    "receiver",
];

/// Every firmware layer, if the device has feature 0x0003.
pub fn firmware(ch: &mut dyn Channel) -> Result<Vec<Firmware>, Error> {
    if !ch.table().has(DEVICE_FW_VERSION) {
        return Ok(Vec::new());
    }
    let count = byte(&ch.feature(DEVICE_FW_VERSION, 0, &[])?, 0)?;
    let mut layers = Vec::with_capacity(usize::from(count));
    for index in 0..count {
        let info = ch.feature(DEVICE_FW_VERSION, 1, &[index])?;
        let layer = match byte(&info, 0)? & 0x0F {
            level @ (0 | 1) => {
                if info.len() < 8 {
                    return Err(Error::Refused("a firmware entry too short".into()));
                }
                let build = u16::from_be_bytes([info[6], info[7]]);
                let mut version = format!("{:02X}.{:02X}", info[4], info[5]);
                if build != 0 {
                    version += &format!(".B{build:04X}");
                }
                let extras = info.get(9..).unwrap_or_default();
                let end = extras.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
                Firmware {
                    kind: if level == 0 {
                        FirmwareKind::Firmware
                    } else {
                        FirmwareKind::Bootloader
                    },
                    name: String::from_utf8_lossy(&info[1..4]).into_owned(),
                    version,
                    extras: (end > 0).then(|| extras[..end].to_vec()),
                }
            }
            2 => Firmware {
                kind: FirmwareKind::Hardware,
                name: String::new(),
                version: byte(&info, 1)?.to_string(),
                extras: None,
            },
            _ => Firmware {
                kind: FirmwareKind::Other,
                name: String::new(),
                version: String::new(),
                extras: None,
            },
        };
        layers.push(layer);
    }
    Ok(layers)
}

/// HID++ 1.0 firmware, from register 0xF1: what a receiver reports.
pub fn register_firmware(ch: &mut dyn Channel) -> Result<Vec<Firmware>, Error> {
    // Ported from Solaar 1.1.20's hidpp10.py, `get_firmware`.
    let mut read = |item: u8| -> Result<Option<Vec<u8>>, Error> {
        Ok(soft(ch.register(0x81, FIRMWARE_REGISTER, &[item]))?.filter(|r| r.len() >= 3))
    };
    let version = |r: &[u8]| format!("{:02X}.{:02X}", r[1], r[2]);
    let Some(main) = read(0x01)? else {
        return Ok(Vec::new());
    };
    let mut firmware = version(&main);
    if let Some(build) = read(0x02)? {
        firmware += &format!(".B{:02X}{:02X}", build[1], build[2]);
    }
    let layer = |kind, version| Firmware {
        kind,
        name: String::new(),
        version,
        extras: None,
    };
    let mut layers = vec![layer(FirmwareKind::Firmware, firmware)];
    if let Some(bootloader) = read(0x04)? {
        layers.push(layer(FirmwareKind::Bootloader, version(&bootloader)));
    }
    if let Some(other) = read(0x03)? {
        layers.push(layer(FirmwareKind::Other, version(&other)));
    }
    Ok(layers)
}

/// The HID++ 1.0 firmware register.
const FIRMWARE_REGISTER: u8 = 0xF1;

/// A device's key: its model name, without a leading "Logitech ", in
/// lowercase, with every run of other characters than a–z and 0–9 one `-`.
pub fn slug(name: &str) -> String {
    let name = name.trim();
    let name = name.strip_prefix("Logitech ").unwrap_or(name);
    let mut slug = String::with_capacity(name.len());
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    slug
}

/// What Famulus calls a kind of device, by Solaar's name for it.
pub fn device_kind(solaar: &str) -> DeviceKind {
    match solaar {
        "mouse" | "trackball" | "touchpad" => DeviceKind::Mouse,
        "keyboard" | "numpad" => DeviceKind::Keyboard,
        "headset" => DeviceKind::Headset,
        _ => DeviceKind::Other,
    }
}

/// What Famulus calls a descriptor's kind of device.
pub fn descriptor_kind(kind: DeviceType) -> DeviceKind {
    match kind {
        DeviceType::Mouse | DeviceType::Trackball | DeviceType::Touchpad => DeviceKind::Mouse,
        DeviceType::Keyboard | DeviceType::Numpad => DeviceKind::Keyboard,
        DeviceType::Headset => DeviceKind::Headset,
        DeviceType::Presenter
        | DeviceType::Remote
        | DeviceType::Tablet
        | DeviceType::Gamepad
        | DeviceType::Joystick => DeviceKind::Other,
    }
}
