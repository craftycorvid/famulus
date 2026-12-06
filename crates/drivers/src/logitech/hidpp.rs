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
use famulus_hid::TransportError;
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
    /// An answer that isn't a value the setting has, such as a choice it
    /// doesn't offer; or a value it can't take.
    Invalid(String),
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
        Self {
            index,
            id: u16::from_be_bytes([sub_id, address]),
            params: params.to_vec(),
            long: false,
        }
    }

    /// A HID++ 2.0 feature call, with Famulus's software ID.
    pub fn feature(index: u8, feature: u8, function: u8, params: &[u8], long: bool) -> Self {
        Self {
            index,
            id: u16::from_be_bytes([feature, (function << 4) | SOFTWARE_ID]),
            params: params.to_vec(),
            long,
        }
    }

    /// The report to write.
    pub fn frame(&self) -> Vec<u8> {
        let [first, second] = self.id.to_be_bytes();
        // base.write: long when asked, when more than 3 parameters, and for a
        // long register write.
        let long = self.long || self.params.len() > SHORT_LEN - 4 || first == 0x82;
        let (report, length) = if long {
            (LONG, LONG_LEN)
        } else {
            (SHORT, SHORT_LEN)
        };
        assert!(
            self.params.len() <= length - 4,
            "a HID++ request takes at most 16 bytes of parameters"
        );
        let mut frame = Vec::with_capacity(length);
        frame.extend_from_slice(&[report, self.index, first, second]);
        frame.extend_from_slice(&self.params);
        frame.resize(length, 0);
        frame
    }

    /// How long its answer may take.
    pub fn timeout(&self) -> Duration {
        let timeout = if self.index == DIRECT {
            DIRECT_TIMEOUT
        } else {
            DEVICE_TIMEOUT
        };
        // "be extra patient on long register read"
        if self.id >> 8 == 0x83 {
            timeout * 2
        } else {
            timeout
        }
    }

    /// What `report` says about this request: nothing if it isn't the answer,
    /// otherwise the reply's data after its two header bytes, or the error.
    pub fn answer(&self, report: &[u8]) -> Option<Result<Vec<u8>, Error>> {
        let (kind, index, data) = parse(report)?;
        // A Bluetooth device answers 0xff on 0x00.
        if index != self.index && index != self.index ^ 0xFF {
            return None;
        }
        let id = self.id.to_be_bytes();
        if kind == SHORT && data[0] == 0x8F && data[1..3] == id {
            return Some(Err(hidpp10_error(data[3])));
        }
        if data[0] == 0xFF && data[1..3] == id {
            return Some(Err(Error::Refused(hidpp20_error(data[3]))));
        }
        if data[..2] != id {
            return None;
        }
        // Pairing information and firmware answer for the slot they're asked.
        if self.index == DIRECT
            && (self.id == 0x83B5 || self.id == 0x81F1)
            && data.get(2) != self.params.first()
        {
            return None;
        }
        Some(Ok(data[2..].to_vec()))
    }
}

/// A HID++ report's kind, device index and data, if it is one.
fn parse(report: &[u8]) -> Option<(u8, u8, &[u8])> {
    let length = match *report.first()? {
        SHORT => SHORT_LEN,
        LONG => LONG_LEN,
        VERY_LONG => VERY_LONG_LEN,
        _ => return None,
    };
    (report.len() == length).then(|| (report[0], report[1], &report[2..]))
}

/// A HID++ 1.0 error reply's code, as what it means for the request.
pub fn hidpp10_error(code: u8) -> Error {
    match code {
        UNKNOWN_DEVICE | RESOURCE_ERROR => Error::Unreachable,
        _ => Error::Refused(hidpp10_name(code)),
    }
}

const INVALID_SUB_ID_COMMAND: u8 = 0x01;
const CONNECTION_REQUEST_FAILED: u8 = 0x04;
const UNKNOWN_DEVICE: u8 = 0x08;
const RESOURCE_ERROR: u8 = 0x09;

/// Solaar's names for HID++ 1.0 error codes (hidpp10_constants.ErrorCode).
pub fn hidpp10_name(code: u8) -> String {
    let name = match code {
        INVALID_SUB_ID_COMMAND => "invalid sub id command",
        0x02 => "invalid address",
        0x03 => "invalid value",
        CONNECTION_REQUEST_FAILED => "connection request failed",
        0x05 => "too many devices",
        0x06 => "already exists",
        0x07 => "busy",
        UNKNOWN_DEVICE => "unknown device",
        RESOURCE_ERROR => "resource error",
        0x0A => "request unavailable",
        0x0B => "unsupported parameter value",
        0x0C => "wrong pin code",
        _ => return format!("unknown error {code:#04x}"),
    };
    name.into()
}

/// Solaar's names for HID++ 2.0 error codes (hidpp20_constants.ErrorCode).
pub fn hidpp20_error(code: u8) -> String {
    let name = match code {
        0x01 => "unknown",
        0x02 => "invalid argument",
        0x03 => "out of range",
        0x04 => "hardware error",
        0x05 => "logitech error",
        0x06 => "invalid feature index",
        0x07 => "invalid function",
        0x08 => "busy",
        0x09 => "unsupported",
        _ => return format!("unknown error {code:#04x}"),
    };
    name.into()
}

impl From<TransportError> for Error {
    fn from(e: TransportError) -> Self {
        match e {
            TransportError::Timeout => Error::Timeout,
            TransportError::Gone => Error::Gone,
            TransportError::Io(e) => Error::Io(e),
        }
    }
}

/// Sends `request` and waits for its answer. Other reports go to the
/// session's notifications.
pub fn request(cx: &mut Cx, clock: &dyn Clock, request: &Request) -> Result<Vec<u8>, Error> {
    let deadline = clock.now() + request.timeout();
    let report = cx.exchange_until(&request.frame(), deadline, &|r| request.answer(r).is_some())?;
    request
        .answer(&report)
        .expect("the report was taken as the answer")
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
    let ping = Request::feature(index, 0x00, 0x1, &[0, 0, mark], long);
    let id = ping.id.to_be_bytes();
    let answers = |report: &[u8]| match parse(report) {
        Some((kind, at, data)) if at == index || at == index ^ 0xFF => {
            let version = data[..2] == id && data.get(4) == Some(&mark);
            let error = kind == SHORT && data[0] == 0x8F && data[1..3] == id;
            version || error
        }
        _ => false,
    };
    // Solaar waits as long as for any request to a device.
    let deadline = clock.now() + DEVICE_TIMEOUT;
    let report = match cx.exchange_until(&ping.frame(), deadline, &answers) {
        Ok(report) => report,
        Err(TransportError::Timeout) => return Ok(Ping::Unreachable),
        Err(e) => return Err(e.into()),
    };
    let data = &report[2..];
    if data[0] != 0x8F {
        return Ok(Ping::Version(Protocol {
            major: data[2],
            minor: data[3],
        }));
    }
    Ok(match data[3] {
        // A HID++ 1.0 device doesn't know the root feature.
        INVALID_SUB_ID_COMMAND => Ping::Version(Protocol { major: 1, minor: 0 }),
        UNKNOWN_DEVICE => Ping::NoSuchDevice,
        // A resource error, a failed connection request, and anything else
        // Solaar reads as no answer.
        _ => Ping::Unreachable,
    })
}

impl From<Error> for DriverError {
    fn from(e: Error) -> Self {
        match e {
            Error::Unreachable | Error::Gone => DriverError::Offline,
            Error::Refused(name) => DriverError::Rejected(name),
            Error::Timeout => DriverError::Rejected("the device didn't answer".into()),
            Error::Io(e) | Error::Invalid(e) => DriverError::Rejected(e),
        }
    }
}
