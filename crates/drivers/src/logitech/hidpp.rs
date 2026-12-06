// SPDX-License-Identifier: GPL-3.0-or-later
//! HID++ messages: framing, Famulus's software ID, matching replies to their
//! requests, and HID++ errors.
//!
//! Ported from Solaar 1.1.20, logitech_receiver/base.py (`write`, `request`,
//! `ping`), hidpp10_constants.py and hidpp20_constants.py (`ErrorCode`).
//! Solaar: Copyright (C) 2012-2013 Daniel Pavel, and contributors;
//! GPL-2.0-or-later.

use crate::clock::Clock;
use crate::{Cx, DriverError};
use famulus_devicedb::logitech::Protocol;
use std::time::Duration;

/// Report IDs, and each report's length with its ID.
pub const SHORT: u8 = 0x10;
pub const LONG: u8 = 0x11;
pub const VERY_LONG: u8 = 0x12;
pub const SHORT_LEN: usize = 7;
pub const LONG_LEN: usize = 20;
pub const VERY_LONG_LEN: usize = 64;

/// Famulus's HID++ 2.0 software ID. Solaar uses 0x0B, G HUB 0x0D, OpenRGB
/// 0x07, LGSTrayEx 0x0A, device firmware 0x0F and the Linux kernel 0x01.
pub const SOFTWARE_ID: u8 = 0x0C;

/// The device index of a receiver itself, and of a device on its own USB
/// interface.
pub const DIRECT: u8 = 0xFF;

/// Solaar's timeouts: for device index [`DIRECT`], and behind a receiver.
pub const DIRECT_TIMEOUT: Duration = Duration::from_millis(900);
pub const DEVICE_TIMEOUT: Duration = Duration::from_secs(4);

/// A HID++ request: a register (HID++ 1.0) or a feature call (HID++ 2.0).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub index: u8,
    /// Sub-ID and address, or feature index and function with the software ID.
    pub id: u16,
    pub params: Vec<u8>,
    /// Long even if the parameters would fit a short report.
    pub long: bool,
}

/// What went wrong with a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The receiver can't reach the device (HID++ 1.0 "unknown device",
    /// "resource error").
    Unreachable,
    /// Any other HID++ error reply, by Solaar's name for it.
    Refused(String),
    /// No answer in time.
    Timeout,
    /// The interface is gone.
    Gone,
    Io(String),
}

/// What a ping found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ping {
    /// The device answered, with its HID++ version.
    Version(Protocol),
    /// It's paired but can't be reached now: off, asleep or out of range.
    Unreachable,
    /// Nothing is paired in that slot.
    NoSuchDevice,
}

impl Request {
    /// A HID++ 1.0 register request.
    pub fn register(index: u8, sub_id: u8, address: u8, params: &[u8]) -> Self {
        let _ = (index, sub_id, address, params);
        todo!("m1-logitech: hidpp")
    }

    /// A HID++ 2.0 feature call, with Famulus's software ID.
    pub fn feature(index: u8, feature: u8, function: u8, params: &[u8], long: bool) -> Self {
        let _ = (index, feature, function, params, long);
        todo!("m1-logitech: hidpp")
    }

    /// The report to write.
    pub fn frame(&self) -> Vec<u8> {
        todo!("m1-logitech: hidpp")
    }

    /// How long its answer may take.
    pub fn timeout(&self) -> Duration {
        todo!("m1-logitech: hidpp")
    }

    /// What `report` says about this request: nothing if it isn't the answer,
    /// otherwise the reply's data after its two header bytes, or the error.
    pub fn answer(&self, report: &[u8]) -> Option<Result<Vec<u8>, Error>> {
        let _ = report;
        todo!("m1-logitech: hidpp")
    }
}

/// Sends `request` and waits for its answer. Other reports go to the
/// session's notifications.
pub fn request(cx: &mut Cx, clock: &dyn Clock, request: &Request) -> Result<Vec<u8>, Error> {
    let _ = (cx, clock, request);
    todo!("m1-logitech: hidpp")
}

/// Pings device `index`: root feature function 1, with `mark` to tell its
/// answer from an earlier ping's.
pub fn ping(
    cx: &mut Cx,
    clock: &dyn Clock,
    index: u8,
    mark: u8,
    long: bool,
) -> Result<Ping, Error> {
    let _ = (cx, clock, index, mark, long);
    todo!("m1-logitech: hidpp")
}

impl From<Error> for DriverError {
    fn from(e: Error) -> Self {
        let _ = e;
        todo!("m1-logitech: hidpp")
    }
}
