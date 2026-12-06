// SPDX-License-Identifier: GPL-3.0-or-later
//! Receivers: each family's start, the pairing information of its slots, and
//! connection notifications.
//!
//! Ported from Solaar 1.1.20: logitech_receiver/receiver.py (`Receiver` and
//! its families), hidpp10.py and hidpp10_constants.py (the registers and
//! device kinds), notifications.py and base.py (`make_notification`), and
//! solaar/listener.py (the start, and which notifications reach a device).
//! Solaar: Copyright (C) 2012-2013 Daniel Pavel, and contributors;
//! GPL-2.0-or-later.

use super::channel::Channel;
use super::hidpp::Error;
use famulus_devicedb::logitech::ReceiverFamily;

/// What a receiver's start found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    /// How many devices it pairs.
    pub max_devices: u8,
    /// Its notification flags, read back after turning them on.
    pub flags: Option<u32>,
    pub paired: Vec<Paired>,
}

/// A paired device, from its slot's pairing information.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paired {
    pub slot: u8,
    pub wpid: u16,
    /// By Solaar's HID++ 1.0 names, if it names the kind.
    pub kind: Option<&'static str>,
    /// Read only for a wpid with no descriptor.
    pub codename: Option<String>,
}

/// What a connection notification says about a slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub slot: u8,
    pub link: Link,
    /// The wpid and kind a HID++ 1.0 connection notification carries.
    pub wpid: Option<u16>,
    pub kind: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Up,
    Down,
    Unpaired,
}

/// Starts a receiver as Solaar does: reads what it is, turns on its
/// connection notifications, reads each slot's pairing information, then
/// asks it to report which devices are connected. `product_max` is the
/// receiver table's number of devices, and `described` whether a wpid has a
/// descriptor. Only a receiver that's gone fails it: Solaar reads any other
/// failed request as no answer.
pub fn start(
    ch: &mut dyn Channel,
    family: ReceiverFamily,
    product_max: Option<u8>,
    described: &dyn Fn(u16) -> bool,
) -> Result<Started, Error> {
    let default_max = product_max.unwrap_or(1);
    // What the receiver is: Solaar keeps its serial, and the number of
    // devices it pairs.
    let max_devices = match family {
        ReceiverFamily::Bolt => {
            soft(ch.register(READ_LONG, BOLT_UNIQUE_ID, &[]))?;
            default_max
        }
        ReceiverFamily::Mhz27 => default_max,
        _ => match soft(ch.register(READ_LONG, RECEIVER_INFO, &[RECEIVER_INFORMATION]))? {
            Some(info) => match info.get(6) {
                Some(&max) if (1..=6).contains(&max) => max,
                _ => default_max,
            },
            None => default_max,
        },
    };
    soft(ch.register(WRITE, DEVICES_CONFIGURATION, &[0xFF]))?;
    let bits = (WIRELESS | SOFTWARE_PRESENT).to_be_bytes();
    soft(ch.register(WRITE, NOTIFICATIONS, &bits[1..]))?;
    let flags = soft(ch.register(READ, NOTIFICATIONS, &[]))?
        .filter(|r| r.len() >= 3)
        .map(|r| u32::from_be_bytes([0, r[0], r[1], r[2]]));
    // Slots up to 7, as some receivers pair past their maximum, until the
    // count of paired devices is found.
    let count = soft(ch.register(READ, RECEIVER_CONNECTION, &[]))?
        .and_then(|r| r.get(1).copied())
        .unwrap_or(0);
    let mut found = Vec::new();
    for slot in 1..=7 {
        if found.len() >= usize::from(count) {
            break;
        }
        if let Some(device) = paired(ch, family, slot, described)? {
            found.push(device);
        }
    }
    soft(ch.register(WRITE, RECEIVER_CONNECTION, &[CONNECT_DEVICES]))?;
    Ok(Started {
        max_devices,
        flags,
        paired: found,
    })
}

/// Reads slot `slot`'s pairing information, and its codename if the wpid
/// has no descriptor: `None` if nothing is paired there, or the receiver
/// doesn't say.
pub fn paired(
    ch: &mut dyn Channel,
    family: ReceiverFamily,
    slot: u8,
    described: &dyn Fn(u16) -> bool,
) -> Result<Option<Paired>, Error> {
    let (wpid, kind) = match family {
        // No pairing registers: the device's connection notification says.
        ReceiverFamily::Mhz27 => return Ok(None),
        ReceiverFamily::Bolt => {
            let Some(info) = long_read(ch, &[BOLT_PAIRING_INFORMATION + slot])? else {
                return Ok(None);
            };
            (
                u16::from_be_bytes([info[3], info[2]]),
                hidpp10_kind(info[1] & 0x0F),
            )
        }
        _ => {
            let found = match long_read(ch, &[PAIRING_INFORMATION + slot - 1])? {
                Some(info) => (
                    u16::from_be_bytes([info[3], info[4]]),
                    hidpp10_kind(info[7] & 0x0F),
                ),
                // An old Nano receiver may have only an undocumented register.
                None if family != ReceiverFamily::Unifying => {
                    match long_read(ch, &[UNDOCUMENTED_PAIRING])? {
                        Some(info) => (u16::from_be_bytes([info[3], info[4]]), hidpp10_kind(0)),
                        None => return Ok(None),
                    }
                }
                None => return Ok(None),
            };
            // Solaar reads the serial and power switch from here, or for some
            // Nano receivers from another undocumented register; Famulus keeps
            // neither, but asks as Solaar does.
            if long_read(ch, &[EXTENDED_PAIRING_INFORMATION + slot - 1])?.is_none() {
                soft(ch.register(READ_LONG, UNDOCUMENTED_SERIAL, &[]))?;
            }
            found
        }
    };
    let codename = if described(wpid) {
        None
    } else {
        codename(ch, family, slot)?
    };
    Ok(Some(Paired {
        slot,
        wpid,
        kind,
        codename,
    }))
}

/// The codename the receiver keeps for slot `slot`, if it says.
pub fn codename(
    ch: &mut dyn Channel,
    family: ReceiverFamily,
    slot: u8,
) -> Result<Option<String>, Error> {
    let name = match family {
        ReceiverFamily::Bolt => long_read(ch, &[BOLT_DEVICE_NAME + slot, 0x01])?
            .map(|r| r[3..3 + usize::from(r[2].min(14)).min(r.len() - 3)].to_vec()),
        _ => long_read(ch, &[DEVICE_NAME + slot - 1])?
            .map(|r| r[2..2 + usize::from(r[1]).min(r.len() - 2)].to_vec()),
    };
    // Solaar keeps no codename that's empty.
    Ok(name
        .filter(|n| !n.is_empty())
        .map(|n| String::from_utf8_lossy(&n).into_owned()))
}

/// The kind of a 27 MHz device, by its slot.
pub fn mhz27_kind(slot: u8) -> Option<&'static str> {
    match slot {
        1 | 2 => hidpp10_kind(2),
        3 => hidpp10_kind(1),
        4 => hidpp10_kind(3),
        _ => None,
    }
}

/// Solaar's names for HID++ 1.0 device kinds (hidpp10_constants.DEVICE_KIND).
pub fn hidpp10_kind(code: u8) -> Option<&'static str> {
    Some(match code {
        0 => "unknown",
        1 => "keyboard",
        2 => "mouse",
        3 => "numpad",
        4 => "presenter",
        7 => "remote",
        8 => "trackball",
        9 => "touchpad",
        10 => "tablet",
        11 => "gamepad",
        12 => "joystick",
        13 => "headset",
        14 => "remote control",
        15 => "receiver",
        _ => return None,
    })
}

// Registers (hidpp10_constants.Registers) by address, and sub-IDs. A long
// register (0x2xx) is read with sub-ID 0x83.
const WRITE: u8 = 0x80;
const READ: u8 = 0x81;
const READ_LONG: u8 = 0x83;
const NOTIFICATIONS: u8 = 0x00;
const RECEIVER_CONNECTION: u8 = 0x02;
const DEVICES_CONFIGURATION: u8 = 0x03;
const RECEIVER_INFO: u8 = 0xB5;
const UNDOCUMENTED_SERIAL: u8 = 0xD5;
const BOLT_UNIQUE_ID: u8 = 0xFB;

// Receiver information sub-registers (InfoSubRegisters).
const RECEIVER_INFORMATION: u8 = 0x03;
const UNDOCUMENTED_PAIRING: u8 = 0x04;
const PAIRING_INFORMATION: u8 = 0x20;
const EXTENDED_PAIRING_INFORMATION: u8 = 0x30;
const DEVICE_NAME: u8 = 0x40;
const BOLT_PAIRING_INFORMATION: u8 = 0x50;
const BOLT_DEVICE_NAME: u8 = 0x60;

// Notification flags (NotificationFlag), and the connection register's
// request to report the connected devices.
const WIRELESS: u32 = 0x00_0100;
const SOFTWARE_PRESENT: u32 = 0x00_0800;
const CONNECT_DEVICES: u8 = 0x02;

/// Solaar reads a failed request as no answer; only a receiver that's gone
/// stops what's under way.
fn soft(result: Result<Vec<u8>, Error>) -> Result<Option<Vec<u8>>, Error> {
    match result {
        Ok(reply) => Ok(Some(reply)),
        Err(e @ (Error::Gone | Error::Io(_))) => Err(e),
        Err(Error::Unreachable | Error::Refused(_) | Error::Timeout) => Ok(None),
    }
}

/// A receiver information read, as the 16 bytes a long reply has.
fn long_read(ch: &mut dyn Channel, params: &[u8]) -> Result<Option<Vec<u8>>, Error> {
    Ok(
        soft(ch.register(READ_LONG, RECEIVER_INFO, params))?.map(|mut r| {
            r.resize(r.len().max(16), 0);
            r
        }),
    )
}

/// What a report from the receiver says about a slot's connection, if it's
/// a connection notification. A HID++ 1.0 link going down tells the
/// receiver its configuration is pending, as Solaar does.
pub fn connection(ch: &mut dyn Channel, report: &[u8]) -> Result<Option<Connection>, Error> {
    let Some(n) = notification(report) else {
        return Ok(None);
    };
    // The receiver's own notifications are at 0xFF.
    if !(1..=16).contains(&n.slot) {
        return Ok(None);
    }
    let (link, wpid, kind) = if n.report == DJ_SHORT {
        // DJ pairing and unpairing come as HID++ 1.0 notifications too.
        match n.sub_id {
            CONNECTED if n.address & 0x01 == 0 => (Link::Up, None, None),
            CONNECTED => (Link::Down, None, None),
            _ => return Ok(None),
        }
    } else {
        match (n.sub_id, n.address) {
            (CONNECT_DISCONNECT, 0x02) => (Link::Unpaired, None, None),
            // The 27 MHz protocol: always connected, the wpid's low byte only.
            (DJ_PAIRING, 0x02) => (Link::Up, Some(u16::from(n.data[2])), mhz27_kind(n.slot)),
            (DJ_PAIRING, 0x00) => return Ok(None),
            (DJ_PAIRING, _) => {
                let link = if n.data[0] & 0x40 == 0 {
                    Link::Up
                } else {
                    Link::Down
                };
                let wpid = u16::from_be_bytes([n.data[2], n.data[1]]);
                (link, Some(wpid), hidpp10_kind(n.data[0] & 0x0F))
            }
            (POWER, 0x01) => (Link::Up, None, None),
            _ => return Ok(None),
        }
    };
    // Only a HID++ 1.0 link going down: Solaar sends nothing for the DJ form.
    if link == Link::Down && n.report != DJ_SHORT {
        soft(ch.register(WRITE, DEVICES_CONFIGURATION, &[0xFF]))?;
    }
    Ok(Some(Connection {
        slot: n.slot,
        link,
        wpid,
        kind,
    }))
}

// Notification sub-IDs (common.Notification).
const CONNECT_DISCONNECT: u8 = 0x40;
const DJ_PAIRING: u8 = 0x41;
const CONNECTED: u8 = 0x42;
const POWER: u8 = 0x4B;

/// The DJ report Solaar reads notifications from.
const DJ_SHORT: u8 = 0x20;

/// A notification: a report that isn't a reply.
pub(crate) struct Notification<'a> {
    pub report: u8,
    pub slot: u8,
    pub sub_id: u8,
    pub address: u8,
    pub data: &'a [u8],
}

/// Whether `report` is a notification, and if so its parts (Solaar's
/// `make_notification`, for the reports Solaar reads).
pub(crate) fn notification(report: &[u8]) -> Option<Notification<'_>> {
    let length = match *report.first()? {
        0x10 => 7,
        0x11 => 20,
        DJ_SHORT => 15,
        0x21 => 32,
        _ => return None,
    };
    if report.len() != length {
        return None;
    }
    let (sub_id, address, data) = (report[2], report[3], &report[4..]);
    // A HID++ 1.0 register reply, or an error.
    if sub_id & 0x80 != 0 {
        return None;
    }
    // DJ input reports.
    if report[0] == DJ_SHORT && sub_id < 0x10 {
        return None;
    }
    // A no-op.
    if sub_id == 0x00 && address & 0x0F == 0 {
        return None;
    }
    let short = report.len() == 7;
    let is = sub_id >= 0x40
        // HID++ 1.0 battery events.
        || (matches!(sub_id, 0x07 | 0x0D) && short && data[2] == 0)
        // A HID++ 1.0 illumination event.
        || (sub_id == 0x17 && short)
        // HID++ 2.0 feature notifications have software ID 0.
        || address & 0x0F == 0;
    is.then_some(Notification {
        report: report[0],
        slot: report[1],
        sub_id,
        address,
        data,
    })
}
