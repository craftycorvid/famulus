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
    let _ = (ch, family, product_max, described);
    todo!("m1-logitech: receivers")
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
    let _ = (ch, family, slot, described);
    todo!("m1-logitech: receivers")
}

/// What a report from the receiver says about a slot's connection, if it's
/// a connection notification. A link going down tells the receiver its
/// configuration is pending, as Solaar does.
pub fn connection(ch: &mut dyn Channel, report: &[u8]) -> Result<Option<Connection>, Error> {
    let _ = (ch, report);
    todo!("m1-logitech: receivers")
}
