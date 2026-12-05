// SPDX-License-Identifier: GPL-3.0-or-later
//! What a driver session talks to: write a report, wait for a report.

use std::collections::VecDeque;
use std::fmt;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// Nothing (that matched) arrived in time.
    Timeout,
    /// The interface is gone.
    Gone,
    /// The OS refused, or a replay didn't match; the message says which.
    Io(String),
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TransportError::Timeout => write!(f, "the device didn't answer in time"),
            TransportError::Gone => write!(f, "the device is gone"),
            TransportError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for TransportError {}

/// The two kinds of report a host sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportType {
    Output,
    Feature,
}

/// One claimed HID interface, as a session sees it.
pub trait Transport {
    /// Sends one output report (report id first).
    fn write(&mut self, report: &[u8]) -> Result<(), TransportError>;
    /// Sends one feature report (report id first).
    fn write_feature(&mut self, report: &[u8]) -> Result<(), TransportError>;
    /// The next input report, waiting until `deadline` at the latest.
    fn read(&mut self, deadline: Instant) -> Result<Vec<u8>, TransportError>;
}

/// Writes `request`, then waits up to `timeout` for a report that `matches`.
/// Reports that don't match are queued in `unmatched`, for the session to
/// handle as notifications once it's done.
pub fn exchange(
    io: &mut dyn Transport,
    request: &[u8],
    timeout: Duration,
    matches: &dyn Fn(&[u8]) -> bool,
    unmatched: &mut VecDeque<Vec<u8>>,
) -> Result<Vec<u8>, TransportError> {
    io.write(request)?;
    let deadline = Instant::now() + timeout;
    loop {
        let report = io.read(deadline)?;
        if matches(&report) {
            return Ok(report);
        }
        unmatched.push_back(report);
    }
}

/// No interface at all, for drivers that need none (`demo`).
pub struct NullTransport;

impl Transport for NullTransport {
    fn write(&mut self, _report: &[u8]) -> Result<(), TransportError> {
        Err(TransportError::Gone)
    }
    fn write_feature(&mut self, _report: &[u8]) -> Result<(), TransportError> {
        Err(TransportError::Gone)
    }
    fn read(&mut self, _deadline: Instant) -> Result<Vec<u8>, TransportError> {
        Err(TransportError::Gone)
    }
}

/// Lowercase hex, two digits a byte.
pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_hex(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(2) {
        return Err(format!("odd number of hex digits in {text:?}"));
    }
    (0..text.len())
        .step_by(2)
        .map(|i| {
            text.get(i..i + 2)
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .ok_or_else(|| format!("not hex: {text:?}"))
        })
        .collect()
}

impl dyn Transport + '_ {
    /// The same as [`exchange`].
    pub fn exchange(
        &mut self,
        request: &[u8],
        timeout: Duration,
        matches: &dyn Fn(&[u8]) -> bool,
        unmatched: &mut VecDeque<Vec<u8>>,
    ) -> Result<Vec<u8>, TransportError> {
        exchange(self, request, timeout, matches, unmatched)
    }
}
