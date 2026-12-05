// SPDX-License-Identifier: GPL-3.0-or-later
//! The device manager's half that runs on each worker, beside its session.
//!
//! It keeps each device's current values, checks every write (the value,
//! locks, online state) before the driver sees it, decides what gets stored,
//! and runs the online sequence: refresh, re-apply stored `host` values in
//! the driver's order, then report online. All of that can take round trips
//! to the device, which is why it runs here and not on the core thread. The
//! core gives devices their ids, keeps the store, routes requests, times them
//! out and sends events.

#![allow(dead_code)] // used by the workers

use famulus_drivers::{Cx, DeviceDesc, DriverError, Session, SessionEvent};
use famulus_hid::Transport;
use famulus_ipc::{Event, RpcError, codes};
use famulus_model::{Battery, DeviceInfo, Kind, Persistence, SettingSpec, Snapshot};
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::time::Instant;

/// What the core asks of a device.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Snapshot,
    Read { setting: String },
    Write { setting: String, value: Value },
    Probe,
}

/// What the runtime tells the core.
#[derive(Debug, Clone, PartialEq)]
pub enum Report {
    /// The answer to a request.
    Reply {
        request: u64,
        result: Result<Value, RpcError>,
    },
    Event(Event),
    /// A value to keep: an accepted `host` value, or a write-only setting's
    /// last-written value.
    Store {
        device: String,
        name: String,
        setting: String,
        value: Value,
    },
}

/// A device's place with the core.
#[derive(Debug, Clone, PartialEq)]
pub struct Assigned {
    pub info: DeviceInfo,
    /// What the store holds for it.
    pub stored: Map<String, Value>,
}

/// The runtime's way to the core.
pub trait Link {
    /// A device appeared. The core gives it an id and says what's stored for it.
    fn appeared(&mut self, desc: &DeviceDesc) -> Assigned;
    fn send(&mut self, report: Report);
}

struct Device {
    info: DeviceInfo,
    desc: DeviceDesc,
    online: bool,
    battery: Option<Battery>,
    /// Current values: readable ones as the device last reported them,
    /// write-only ones as last written.
    values: Map<String, Value>,
    stored: Map<String, Value>,
}

pub struct Runtime {
    session: Box<dyn Session>,
    devices: Vec<Device>,
    unmatched: VecDeque<Vec<u8>>,
}

impl Runtime {
    pub fn new(session: Box<dyn Session>) -> Self {
        Self {
            session,
            devices: Vec::new(),
            unmatched: VecDeque::new(),
        }
    }

    /// Starts the session: it finds its devices.
    pub fn start(&mut self, io: &mut dyn Transport, link: &mut dyn Link) {
        let _ = (io, link);
        todo!("Runtime::start")
    }

    /// Answers one request from the core.
    pub fn request(
        &mut self,
        io: &mut dyn Transport,
        link: &mut dyn Link,
        request: u64,
        device: &str,
        op: Op,
    ) {
        let _ = (io, link, request, device, op);
        todo!("Runtime::request")
    }

    /// An input report nobody was waiting for.
    pub fn report(&mut self, io: &mut dyn Transport, link: &mut dyn Link, report: &[u8]) {
        let _ = (io, link, report);
        todo!("Runtime::report")
    }

    pub fn next_timer(&self) -> Option<Instant> {
        todo!("Runtime::next_timer")
    }

    pub fn timer(&mut self, io: &mut dyn Transport, link: &mut dyn Link) {
        let _ = (io, link);
        todo!("Runtime::timer")
    }

    /// The interface is going away: every device behind it is gone.
    pub fn stop(&mut self, link: &mut dyn Link) {
        let _ = link;
        todo!("Runtime::stop")
    }
}

#[allow(unused_imports)]
use {Cx as _, DriverError as _, Kind as _, Persistence as _, SettingSpec as _, Snapshot as _};
#[allow(unused)]
fn unused() -> (i64, Value, Option<SessionEvent>) {
    (codes::LOCKED, json!(null), None)
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
