// SPDX-License-Identifier: GPL-3.0-or-later
//! Famulus drivers, and the API they implement.
//!
//! A [`Driver`] claims HID interfaces. For each claimed interface it starts a
//! [`Session`], which runs on that interface's worker thread and owns the
//! devices behind it: one for a wired mouse, up to six behind a receiver.
//! The device manager (in famulusd) does everything common to all drivers:
//! ids, validation, locks, storing and re-applying values, and events.

pub mod clock;
pub mod demo;
pub mod logitech;
pub mod steelseries;

use famulus_hid::{Transport, TransportError, exchange};
use famulus_model::{Battery, Connection, DeviceKind, HidInterface, SettingSpec, SupportLevel};
use serde_json::{Map, Value};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Every driver for real hardware, in the order they're asked to claim an
/// interface. The first that claims it gets it. (Logitech arrives with M1's
/// next spec.)
pub fn all() -> Vec<&'static dyn Driver> {
    vec![&steelseries::STEELSERIES]
}

pub trait Driver: Send + Sync {
    /// The first part of its devices' ids: `demo`, `steelseries`, `logitech`.
    fn name(&self) -> &'static str;
    /// Whether this driver handles the interface.
    fn claims(&self, interface: &HidInterface) -> bool;
    /// A session for an interface this driver claimed.
    fn start(&self, interface: &HidInterface) -> Box<dyn Session>;
}

/// One claimed interface and the devices behind it. Every method runs on the
/// interface's worker thread and gets a [`Cx`] for the interface and for
/// reporting [`SessionEvent`]s. Devices are named by the key their driver
/// gave them in [`DeviceDesc`].
pub trait Session: Send {
    /// Finds the devices behind the interface: reports each one as appeared,
    /// then as online once a real request to it succeeds.
    fn start(&mut self, cx: &mut Cx);

    /// A fresh read of a readable setting.
    fn read(&mut self, cx: &mut Cx, key: &str, setting: &str) -> Result<Value, DriverError>;

    /// Writes a value the device manager has already checked. Returns the
    /// value the device accepted, read back where the device can report it.
    fn write(
        &mut self,
        cx: &mut Cx,
        key: &str,
        setting: &str,
        value: &Value,
    ) -> Result<Value, DriverError>;

    /// What the driver knows about a device, as JSON for bug reports.
    fn probe(&mut self, cx: &mut Cx, key: &str) -> Value;

    /// An input report nobody was waiting for: a notification.
    fn report(&mut self, cx: &mut Cx, report: &[u8]) {
        let _ = (cx, report);
    }

    /// When the session next wants [`Session::timer`] called, if ever. Only
    /// for devices that can't report a change themselves (DESIGN section 6).
    fn next_timer(&self) -> Option<Instant> {
        None
    }

    fn timer(&mut self, cx: &mut Cx) {
        let _ = cx;
    }

    /// A request is about to be refused because the device is offline: one
    /// last look, for devices that can't say when they wake (a sleeping
    /// 2.4 GHz mouse). Reporting it online lets the request through.
    fn check(&mut self, cx: &mut Cx, key: &str) {
        let _ = (cx, key);
    }

    /// The worker is stopping, because the interface is gone or the daemon is
    /// quitting: anything owed to the device goes now, if it still can.
    fn stop(&mut self, cx: &mut Cx) {
        let _ = cx;
    }
}

/// A device, as its driver describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceDesc {
    /// Stable and unique within the driver: a serial number where the device
    /// has one, otherwise its USB vendor and product.
    pub key: String,
    pub name: String,
    pub kind: DeviceKind,
    pub support: SupportLevel,
    /// The key of the receiver it's connected through, in the same session.
    pub via: Option<String>,
    /// Which of a device's connections this is, for a device that can have
    /// more than one: the core makes one device of the same key over two.
    pub connection: Option<Connection>,
    /// Label/value pairs such as serial number and firmware, in display order.
    pub details: Vec<(String, String)>,
    /// In the order to re-apply them: a lock's owner before what it locks.
    pub settings: Vec<SettingSpec>,
}

/// What a session reports about its devices.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    Appeared(DeviceDesc),
    /// A device that appeared is described again, with what its discovery
    /// found: its settings, details and their order. Same key; the name, kind
    /// and support it appeared with stay.
    Described(DeviceDesc),
    Gone {
        key: String,
    },
    /// A real request succeeded. `values` holds every readable setting, just
    /// read from the device.
    Online {
        key: String,
        values: Map<String, Value>,
    },
    Offline {
        key: String,
    },
    Battery {
        key: String,
        battery: Option<Battery>,
    },
    /// The device changed a setting itself (a DPI button, for example).
    SettingChanged {
        key: String,
        setting: String,
        value: Value,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverError {
    /// The device is asleep, switched off or out of range.
    Offline,
    /// The device refused the request or didn't answer; the reason says which.
    Rejected(String),
    /// The value fits its setting's spec, but not a rule the spec can't
    /// express; nothing was sent.
    Invalid(String),
}

impl From<TransportError> for DriverError {
    fn from(e: TransportError) -> Self {
        match e {
            TransportError::Gone => DriverError::Offline,
            TransportError::Timeout => DriverError::Rejected("the device didn't answer".into()),
            TransportError::Io(e) => DriverError::Rejected(e),
        }
    }
}

/// What a session's methods get: the interface, lent for this call, and
/// somewhere to put events and the reports nobody was waiting for.
pub struct Cx<'a> {
    pub io: &'a mut dyn Transport,
    events: &'a mut Vec<SessionEvent>,
    unmatched: &'a mut VecDeque<Vec<u8>>,
}

impl<'a> Cx<'a> {
    pub fn new(
        io: &'a mut dyn Transport,
        events: &'a mut Vec<SessionEvent>,
        unmatched: &'a mut VecDeque<Vec<u8>>,
    ) -> Self {
        Self {
            io,
            events,
            unmatched,
        }
    }

    pub fn emit(&mut self, event: SessionEvent) {
        self.events.push(event);
    }

    /// Writes `request` and waits up to `timeout` for a report that `matches`.
    /// Other reports come back to the session through [`Session::report`]
    /// once the current call returns.
    pub fn exchange(
        &mut self,
        request: &[u8],
        timeout: Duration,
        matches: &dyn Fn(&[u8]) -> bool,
    ) -> Result<Vec<u8>, TransportError> {
        exchange(self.io, request, timeout, matches, self.unmatched)
    }

    /// [`Cx::exchange`], waiting until `deadline`, from the session's clock.
    pub fn exchange_until(
        &mut self,
        request: &[u8],
        deadline: Instant,
        matches: &dyn Fn(&[u8]) -> bool,
    ) -> Result<Vec<u8>, TransportError> {
        self.io.write(request)?;
        loop {
            let report = self.io.read(deadline)?;
            if matches(&report) {
                return Ok(report);
            }
            self.unmatched.push_back(report);
        }
    }
}
