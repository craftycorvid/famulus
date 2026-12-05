// SPDX-License-Identifier: GPL-3.0-or-later
//! The daemon core: one thread that owns every device and every client.
//!
//! Everything reaches it as a [`CoreEvent`] on one channel, so no state is
//! shared and nothing needs a lock. With nothing happening it blocks in
//! `recv()`: no timers, no polling.

use famulus_hid::Found;
use famulus_ipc::{
    Call, ClaimStatus, Event, HelloResult, InterfaceStatus, Message, PROTOCOL, RpcError, codes,
    negotiate, parse_line,
};
use famulus_model::HidInterface;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// How long hotplug must stay quiet before we rescan. One plug-in produces a
/// burst of OS events (one per interface and collection); this turns it into one scan.
pub const DEBOUNCE: Duration = Duration::from_millis(250);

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
}

/// Finds and opens devices. The real one wraps hidapi; tests use a fake.
pub trait Scanner {
    /// Kept while the device is present; dropping it closes the device.
    type Handle;
    fn scan(&mut self) -> Result<Vec<Found>, String>;
    fn open(&mut self, found: &Found) -> Result<Self::Handle, String>;
}

struct ClientState {
    outbox: Sender<String>,
    subscribed: bool,
}

pub struct Core<S: Scanner> {
    scanner: S,
    devices: Vec<HidInterface>,
    handles: HashMap<String, S::Handle>,
    clients: HashMap<ClientId, ClientState>,
    /// Told the device count whenever it changes (the tray).
    on_count: Box<dyn Fn(usize) + Send>,
    last_count: Option<usize>,
}

impl<S: Scanner> Core<S> {
    pub fn new(scanner: S, on_count: Box<dyn Fn(usize) + Send>) -> Self {
        Self {
            scanner,
            devices: Vec::new(),
            handles: HashMap::new(),
            clients: HashMap::new(),
            on_count,
            last_count: None,
        }
    }

    #[cfg(test)]
    pub fn devices(&self) -> &[HidInterface] {
        &self.devices
    }

    /// Re-enumerates, opens what's new and closes what's gone.
    pub fn rescan(&mut self) {
        let found = match self.scanner.scan() {
            Ok(found) => found,
            Err(e) => {
                eprintln!("famulusd: HID scan failed: {e}");
                return;
            }
        };
        let new: Vec<HidInterface> = found.iter().map(|f| f.info.clone()).collect();
        let (added, removed) = famulus_hid::diff(&self.devices, &new);
        for id in &removed {
            self.handles.remove(id);
        }
        for f in &found {
            if added.iter().any(|a| a.id == f.info.id) {
                match self.scanner.open(f) {
                    Ok(handle) => {
                        self.handles.insert(f.info.id.clone(), handle);
                    }
                    Err(e) => eprintln!(
                        "famulusd: can't open {} ({}): {e}",
                        f.info.id, f.info.product
                    ),
                }
            }
        }
        self.devices = new;
        if self.last_count != Some(self.devices.len()) {
            self.last_count = Some(self.devices.len());
            (self.on_count)(self.devices.len());
        }
    }

    /// Handles one event. Returns false when the daemon should stop.
    pub fn handle(&mut self, event: CoreEvent) -> bool {
        match event {
            CoreEvent::Hotplug => self.rescan(),
            CoreEvent::Connected { client, outbox } => {
                self.clients.insert(
                    client,
                    ClientState {
                        outbox,
                        subscribed: false,
                    },
                );
            }
            CoreEvent::Line { client, line } => self.on_line(client, &line),
            CoreEvent::Disconnected { client } => {
                self.clients.remove(&client);
            }
            CoreEvent::Quit => return false,
        }
        true
    }

    fn on_line(&mut self, client: ClientId, line: &str) {
        let (id, result) = match parse_line(line) {
            Ok(Message::Request { id, method, params }) => {
                let result = Call::parse(&method, params).and_then(|call| self.call(client, call));
                (id, result)
            }
            // Notifications and stray responses need no answer.
            Ok(_) => return,
            Err(e) => (Value::Null, Err(e)),
        };
        self.send(client, &Message::Response { id, result });
    }

    fn call(&mut self, client: ClientId, call: Call) -> Result<Value, RpcError> {
        match call {
            Call::Hello(hello) => {
                negotiate(&hello)?;
                Ok(json!(HelloResult {
                    daemon: "famulusd".into(),
                    version: env!("CARGO_PKG_VERSION").into(),
                    protocol: PROTOCOL,
                }))
            }
            // No driver claims anything yet, so there are no devices.
            Call::DevicesList => Ok(json!([])),
            Call::InterfacesList => Ok(json!(
                self.devices
                    .iter()
                    .map(|interface| InterfaceStatus {
                        interface: interface.clone(),
                        status: ClaimStatus::Unclaimed,
                        driver: None,
                        error: None,
                    })
                    .collect::<Vec<_>>()
            )),
            Call::DeviceSnapshot(p) | Call::DeviceProbe(p) => Err(unknown_device(&p.device)),
            Call::SettingRead(p) => Err(unknown_device(&p.device)),
            Call::SettingWrite(p) => Err(unknown_device(&p.device)),
            Call::EventsSubscribe => {
                if let Some(state) = self.clients.get_mut(&client) {
                    state.subscribed = true;
                }
                Ok(json!(true))
            }
        }
    }

    fn send(&mut self, client: ClientId, message: &Message) {
        if let Some(state) = self.clients.get(&client)
            && state.outbox.send(message.to_line()).is_err()
        {
            self.clients.remove(&client);
        }
    }

    #[allow(dead_code)] // device events return with the device manager
    fn broadcast(&mut self, event: &Event) {
        let line = event.to_message().to_line();
        self.clients
            .retain(|_, state| !state.subscribed || state.outbox.send(line.clone()).is_ok());
    }
}

fn unknown_device(id: &str) -> RpcError {
    RpcError::new(codes::UNKNOWN_DEVICE, format!("no device {id:?}"))
}

/// Runs the core until [`CoreEvent::Quit`] or until every sender is gone.
pub fn run<S: Scanner>(mut core: Core<S>, events: Receiver<CoreEvent>) {
    core.rescan();
    while let Ok(event) = events.recv() {
        if matches!(event, CoreEvent::Hotplug) {
            // Wait for quiet, answering anything else in the meantime.
            let mut deadline = Instant::now() + DEBOUNCE;
            loop {
                match events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(CoreEvent::Hotplug) => deadline = Instant::now() + DEBOUNCE,
                    Ok(other) => {
                        if !core.handle(other) {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            core.rescan();
        } else if !core.handle(event) {
            return;
        }
    }
}

#[cfg(test)]
#[path = "core_tests.rs"]
mod tests;
