// SPDX-License-Identifier: GPL-3.0-or-later
//! The daemon core: one thread that owns the device list, the store and every
//! client.
//!
//! Everything reaches it as a [`CoreEvent`] on one channel, so no state is
//! shared and nothing needs a lock. It never waits on a device: requests go
//! to the device's worker, and the answer comes back as another event. With
//! nothing happening it blocks in `recv()`; it only wakes on a timer while a
//! rescan, a store write or a request deadline is due.

use crate::runtime::{Assigned, Report};
use crate::store::Store;
use crate::worker::Inbox;
use famulus_drivers::{DeviceDesc, Driver};
use famulus_hid::Found;
use famulus_ipc::{Call, Event, InterfaceStatus, RpcError};
use famulus_model::{DeviceStatus, HidInterface};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

/// How long hotplug must stay quiet before we rescan. One plug-in produces a
/// burst of OS events (one per interface and collection); this turns it into one scan.
pub const DEBOUNCE: Duration = Duration::from_millis(250);

/// How long a device's worker gets to answer before the core answers -32016.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

pub type ClientId = u64;

pub enum CoreEvent {
    /// Some HID device may have arrived or left.
    Hotplug,
    /// A client connected; lines for it go to `outbox`.
    Connected {
        client: ClientId,
        outbox: Sender<String>,
    },
    /// One line a client sent.
    Line {
        client: ClientId,
        line: String,
    },
    Disconnected {
        client: ClientId,
    },
    Quit,
    /// A worker's session found a device. The core answers on `reply` with
    /// the device's id and stored values.
    Appeared {
        interface: String,
        driver: &'static str,
        desc: DeviceDesc,
        reply: Sender<Assigned>,
    },
    /// Anything else a worker has to say.
    Worker {
        interface: String,
        report: Report,
    },
}

/// Finds interfaces and starts workers for the claimed ones. The real one
/// uses hidapi; `--demo` and tests use others.
pub trait Backend {
    fn scan(&mut self) -> Result<Vec<Found>, String>;
    /// Opens a claimed interface and starts its worker, which reports to
    /// `core`. Returns the worker's channel.
    fn start(
        &mut self,
        found: &Found,
        driver: &'static dyn Driver,
        core: Sender<CoreEvent>,
    ) -> Result<Inbox, String>;
}

struct ClientState {
    outbox: Sender<String>,
    subscribed: bool,
}

struct DeviceEntry {
    status: DeviceStatus,
    interface: String,
    key: String,
}

struct Pending {
    client: ClientId,
    id: Value,
    device: String,
    deadline: Instant,
}

pub struct Core<B: Backend> {
    backend: B,
    drivers: Vec<&'static dyn Driver>,
    /// The core's own channel, for workers to report on.
    me: Sender<CoreEvent>,
    interfaces: Vec<InterfaceStatus>,
    workers: HashMap<String, Inbox>,
    devices: Vec<DeviceEntry>,
    pending: HashMap<u64, Pending>,
    next_request: u64,
    timeout: Duration,
    store: Store,
    clients: HashMap<ClientId, ClientState>,
    /// Told the device count whenever it changes (the tray).
    on_count: Box<dyn Fn(usize) + Send>,
    last_count: Option<usize>,
}

impl<B: Backend> Core<B> {
    pub fn new(
        backend: B,
        drivers: Vec<&'static dyn Driver>,
        store: Store,
        me: Sender<CoreEvent>,
        on_count: Box<dyn Fn(usize) + Send>,
    ) -> Self {
        Self {
            backend,
            drivers,
            me,
            interfaces: Vec::new(),
            workers: HashMap::new(),
            devices: Vec::new(),
            pending: HashMap::new(),
            next_request: 0,
            timeout: REQUEST_TIMEOUT,
            store,
            clients: HashMap::new(),
            on_count,
            last_count: None,
        }
    }

    /// Tests shorten the request timeout.
    #[cfg(test)]
    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }

    /// Re-enumerates, starts workers for newly claimed interfaces and stops
    /// those of interfaces that are gone.
    pub fn rescan(&mut self) {
        let _ = (HidInterface::clone, &self.backend);
        todo!("Core::rescan")
    }

    /// Handles one event. Returns false when the daemon should stop.
    pub fn handle(&mut self, event: CoreEvent) -> bool {
        let _ = (
            event,
            Call::DevicesList,
            Event::DeviceRemoved {
                device: String::new(),
            },
        );
        let _: Option<RpcError> = None;
        todo!("Core::handle")
    }

    /// When the core next needs to wake up: a request deadline or a store write.
    pub fn next_deadline(&self) -> Option<Instant> {
        todo!("Core::next_deadline")
    }

    /// Does what's due at `now`: times out requests and writes the store.
    pub fn tick(&mut self, now: Instant) {
        let _ = now;
        todo!("Core::tick")
    }
}

/// Runs the core until [`CoreEvent::Quit`] or until every sender is gone.
pub fn run<B: Backend>(core: Core<B>, events: Receiver<CoreEvent>) {
    let _ = (core, events);
    todo!("core::run")
}

#[cfg(test)]
#[path = "core_tests.rs"]
mod tests;
