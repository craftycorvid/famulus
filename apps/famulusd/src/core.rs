// SPDX-License-Identifier: GPL-3.0-or-later
//! The daemon core: one thread that owns the device list, the store and every
//! client.
//!
//! Everything reaches it as a [`CoreEvent`] on one channel, so no state is
//! shared and nothing needs a lock. It never waits on a device: requests go
//! to the device's worker, and the answer comes back as another event. With
//! nothing happening it blocks in `recv()`; it only wakes on a timer while a
//! rescan, a store write or a request deadline is due.

use crate::runtime::{Assigned, Op, Report};
use crate::store::Store;
use crate::worker::{CoreLink, Inbox, WorkerMsg};
use famulus_drivers::{DeviceDesc, Driver, Session};
use famulus_hid::{Found, Inbound};
use famulus_ipc::{
    Call, ClaimStatus, Event, HelloResult, InterfaceStatus, Message, PROTOCOL, RpcError, codes,
    negotiate, parse_line,
};
use famulus_model::{Battery, Connection, DeviceInfo, DeviceStatus, HidInterface};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// How long hotplug must stay quiet before we rescan. One plug-in produces a
/// burst of OS events (one per interface and collection); this turns it into one scan.
pub const DEBOUNCE: Duration = Duration::from_millis(250);

/// How long a device's worker gets to answer before the core answers -32016.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// How long Quit waits for workers to stop, so each session can send what
/// it still owes its device (a SteelSeries flash save).
pub const QUIT_WAIT: Duration = Duration::from_secs(1);

pub type ClientId = u64;

/// Values for a device seen for the first time, from another program's
/// settings (rivalcfg's): given the driver's name and the device.
pub type Importer = Box<dyn Fn(&'static str, &DeviceDesc) -> Map<String, Value> + Send>;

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
        worker: u64,
        driver: &'static str,
        desc: DeviceDesc,
        reply: Sender<Assigned>,
    },
    /// Anything else a worker has to say.
    Worker {
        worker: u64,
        report: Report,
    },
}

/// Finds interfaces and starts workers for the claimed ones. The real one
/// uses hidapi; `--demo` and tests use others.
pub trait Backend {
    fn scan(&mut self) -> Result<Vec<Found>, String>;
    /// Opens a claimed interface and starts a worker running `session`,
    /// which reports through `link`. Returns the worker's channel.
    fn start(
        &mut self,
        found: &Found,
        session: Box<dyn Session>,
        link: CoreLink,
    ) -> Result<Inbox, String>;
}

struct ClientState {
    outbox: Sender<String>,
    subscribed: bool,
}

/// A device as the core lists it, and the connections it's reached through.
struct DeviceEntry {
    /// What clients are told: the shown connection's online state and battery.
    status: DeviceStatus,
    driver: &'static str,
    /// The driver's key for it.
    key: String,
    /// Its connections: one, or a wired and a 2.4 GHz one.
    routes: Vec<Route>,
}

impl DeviceEntry {
    /// The connection the device shows and requests go to: the wired one while
    /// it's online, otherwise the 2.4 GHz one, otherwise the only one.
    fn active(&self) -> Option<&Route> {
        let online = |c| self.routes.iter().find(|r| r.online && r.connection == c);
        online(Some(Connection::Wired))
            .or_else(|| self.routes.iter().find(|r| r.online))
            .or_else(|| {
                self.routes
                    .iter()
                    .find(|r| r.connection == Some(Connection::Wireless))
            })
            .or_else(|| self.routes.first())
    }

    /// Whether another connection of the same device can join it.
    fn takes(&self, driver: &str, desc: &DeviceDesc) -> bool {
        self.driver == driver
            && self.key == desc.key
            && desc.connection.is_some()
            && self
                .routes
                .iter()
                .all(|r| r.connection.is_some() && r.connection != desc.connection)
    }
}

/// One of a device's connections, and its worker.
struct Route {
    worker: u64,
    interface: String,
    key: String,
    connection: Option<Connection>,
    online: bool,
    battery: Option<Battery>,
}

/// A running worker.
struct Worker {
    serial: u64,
    inbox: Inbox,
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
    /// By interface id.
    workers: HashMap<String, Worker>,
    next_worker: u64,
    devices: Vec<DeviceEntry>,
    pending: HashMap<u64, Pending>,
    next_request: u64,
    timeout: Duration,
    store: Store,
    clients: HashMap<ClientId, ClientState>,
    /// Told the device count whenever it changes (the tray).
    on_count: Box<dyn Fn(usize) + Send>,
    last_count: Option<usize>,
    importer: Importer,
}

impl<B: Backend> Core<B> {
    pub fn new(
        backend: B,
        drivers: Vec<&'static dyn Driver>,
        store: Store,
        me: Sender<CoreEvent>,
        on_count: Box<dyn Fn(usize) + Send>,
        importer: Importer,
    ) -> Self {
        Self {
            backend,
            drivers,
            me,
            interfaces: Vec::new(),
            workers: HashMap::new(),
            next_worker: 0,
            devices: Vec::new(),
            pending: HashMap::new(),
            next_request: 0,
            timeout: REQUEST_TIMEOUT,
            store,
            clients: HashMap::new(),
            on_count,
            last_count: None,
            importer,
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
        let found = match self.backend.scan() {
            Ok(found) => found,
            Err(e) => {
                eprintln!("famulusd: HID scan failed: {e}");
                self.count();
                return;
            }
        };
        let old: Vec<HidInterface> = self
            .interfaces
            .iter()
            .map(|i| i.interface.clone())
            .collect();
        let new: Vec<HidInterface> = found.iter().map(|f| f.info.clone()).collect();
        let (added, removed) = famulus_hid::diff(&old, &new);
        for id in &removed {
            self.interfaces.retain(|i| &i.interface.id != id);
            self.stop_worker(id);
        }
        for f in found
            .iter()
            .filter(|f| added.iter().any(|a| a.id == f.info.id))
        {
            let status = self.claim(f);
            self.interfaces.push(status);
        }
        self.count();
    }

    /// Offers an interface to each driver in turn; the first that claims it
    /// gets a worker for it.
    fn claim(&mut self, found: &Found) -> InterfaceStatus {
        let mut status = InterfaceStatus {
            interface: found.info.clone(),
            status: ClaimStatus::Unclaimed,
            driver: None,
            error: None,
        };
        let Some(driver) = self.drivers.iter().copied().find(|d| d.claims(&found.info)) else {
            return status;
        };
        status.driver = Some(driver.name().into());
        self.next_worker += 1;
        let link = CoreLink {
            worker: self.next_worker,
            interface: found.info.id.clone(),
            driver: driver.name(),
            core: self.me.clone(),
        };
        match self.backend.start(found, driver.start(&found.info), link) {
            Ok(inbox) => {
                let worker = Worker {
                    serial: self.next_worker,
                    inbox,
                };
                self.workers.insert(found.info.id.clone(), worker);
                status.status = ClaimStatus::Claimed;
            }
            Err(e) => {
                eprintln!(
                    "famulusd: can't open {} ({}) for {}: {e}",
                    found.info.id,
                    found.info.product,
                    driver.name()
                );
                status.status = ClaimStatus::Failed;
                status.error = Some(e);
            }
        }
        status
    }

    /// Stops an interface's worker and removes its devices.
    fn stop_worker(&mut self, interface: &str) {
        let Some(worker) = self.workers.remove(interface) else {
            return;
        };
        // The worker reports its devices gone too, but it may be stuck in a
        // request to a device that has just left, and the device list can't
        // wait for that. What it says later is ignored: it names a stopped worker.
        let _ = worker
            .inbox
            .send(Inbound::Request(WorkerMsg::Stop { done: None }));
        let gone: Vec<String> = self
            .devices
            .iter()
            .filter(|d| d.routes.iter().any(|r| r.worker == worker.serial))
            .map(|d| d.status.info.id.clone())
            .collect();
        for device in gone {
            self.on_event(worker.serial, Event::DeviceRemoved { device });
        }
    }

    /// Keeps a value a worker accepted, and tells the device's other
    /// connections, so each shows it as last written.
    fn stored(&mut self, from: u64, device: String, name: &str, setting: String, value: Value) {
        self.store
            .set(&device, name, &setting, value.clone(), Instant::now());
        let Some(entry) = self.devices.iter().find(|d| d.status.info.id == device) else {
            return;
        };
        for route in entry.routes.iter().filter(|r| r.worker != from) {
            if let Some(worker) = self.workers.get(&route.interface) {
                let _ = worker.inbox.send(Inbound::Request(WorkerMsg::Stored {
                    device: device.clone(),
                    setting: setting.clone(),
                    value: value.clone(),
                }));
            }
        }
    }

    /// Stops every worker and waits, at most [`QUIT_WAIT`], for their
    /// sessions to finish: what a session still owes its device goes out.
    fn stop_all(&mut self) {
        let (done, finished) = std::sync::mpsc::channel::<()>();
        for (_, worker) in self.workers.drain() {
            let _ = worker.inbox.send(Inbound::Request(WorkerMsg::Stop {
                done: Some(done.clone()),
            }));
        }
        drop(done);
        // Nothing is ever sent: the channel closes when the last worker drops
        // its sender, once its session has stopped.
        if let Err(RecvTimeoutError::Timeout) = finished.recv_timeout(QUIT_WAIT) {
            eprintln!("famulusd: a device didn't finish stopping in time");
        }
    }

    /// Tells the tray the device count when it changes.
    fn count(&mut self) {
        let n = self.devices.len();
        if self.last_count != Some(n) {
            self.last_count = Some(n);
            (self.on_count)(n);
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
                self.pending.retain(|_, p| p.client != client);
            }
            CoreEvent::Quit => {
                self.stop_all();
                self.flush();
                return false;
            }
            CoreEvent::Appeared {
                worker,
                driver,
                desc,
                reply,
            } => self.appeared(worker, driver, desc, &reply),
            CoreEvent::Worker { worker, report } => match report {
                Report::Reply { request, result } => {
                    if let Some(pending) = self.pending.remove(&request) {
                        self.send(
                            pending.client,
                            &Message::Response {
                                id: pending.id,
                                result,
                            },
                        );
                    }
                }
                Report::Event(event) => self.on_event(worker, event),
                Report::Store {
                    device,
                    name,
                    setting,
                    value,
                } => self.stored(worker, device, &name, setting, value),
            },
        }
        true
    }

    /// Gives a new device its id (`<driver>:<key>`, plus `#2`, `#3`… while an
    /// identical one is present) and its stored values, then tells subscribers.
    fn appeared(
        &mut self,
        worker: u64,
        driver: &'static str,
        desc: DeviceDesc,
        reply: &Sender<Assigned>,
    ) {
        let Some(interface) = self
            .workers
            .iter()
            .find(|(_, w)| w.serial == worker)
            .map(|(interface, _)| interface.clone())
        else {
            return; // a worker that has been stopped
        };
        let route = Route {
            worker,
            interface,
            key: desc.key.clone(),
            connection: desc.connection,
            online: false,
            battery: None,
        };
        // Another connection of a device that's already here.
        if let Some(entry) = self.devices.iter_mut().find(|d| d.takes(driver, &desc)) {
            let info = entry.status.info.clone();
            let stored = self.store.values(&info.id);
            if reply.send(Assigned { info, stored }).is_ok() {
                entry.routes.push(route);
            }
            return;
        }
        let base = format!("{driver}:{}", desc.key);
        let taken = |id: &str| self.devices.iter().any(|d| d.status.info.id == id);
        let id = std::iter::once(base.clone())
            .chain((2..).map(|n| format!("{base}#{n}")))
            .find(|id| !taken(id))
            .unwrap_or(base);
        let via = desc.via.as_ref().and_then(|key| {
            self.devices
                .iter()
                .find(|d| d.routes.iter().any(|r| r.worker == worker && &r.key == key))
                .map(|d| d.status.info.id.clone())
        });
        let info = DeviceInfo {
            id: id.clone(),
            name: desc.name.clone(),
            kind: desc.kind,
            driver: driver.into(),
            support: desc.support,
            via,
        };
        if !self.store.has(&id) {
            let now = Instant::now();
            let imported = (self.importer)(driver, &desc);
            self.store.touch(&id, &desc.name, now);
            for (setting, value) in imported {
                self.store.set(&id, &desc.name, &setting, value, now);
            }
        }
        let stored = self.store.values(&id);
        if reply
            .send(Assigned {
                info: info.clone(),
                stored,
            })
            .is_err()
        {
            return; // the worker is gone already
        }
        let status = DeviceStatus {
            info,
            online: false,
            battery: None,
        };
        // Listed by id, so the order doesn't depend on which worker spoke first.
        let at = self
            .devices
            .partition_point(|d| d.status.info.id < status.info.id);
        self.devices.insert(
            at,
            DeviceEntry {
                status: status.clone(),
                driver,
                key: desc.key,
                routes: vec![route],
            },
        );
        self.broadcast(&Event::DeviceAdded(status));
        self.count();
    }

    /// Keeps the device list in step with what workers report, and passes it on.
    fn on_event(&mut self, worker: u64, event: Event) {
        let Some(i) = self.devices.iter().position(|d| {
            d.status.info.id == event.device() && d.routes.iter().any(|r| r.worker == worker)
        }) else {
            // A device we never heard of, already removed, or reported on by a
            // worker that has been stopped.
            return;
        };
        let entry = &mut self.devices[i];
        let Some(route) = entry.routes.iter_mut().find(|r| r.worker == worker) else {
            return;
        };
        match &event {
            Event::DeviceRemoved { .. } => {
                entry.routes.retain(|r| r.worker != worker);
                if entry.routes.is_empty() {
                    self.devices.remove(i);
                    self.broadcast(&event);
                    self.count();
                    return;
                }
            }
            Event::DeviceOnline { online, .. } => {
                route.online = *online;
                if !online {
                    route.battery = None;
                }
            }
            Event::BatteryChanged { battery, .. } => route.battery = battery.clone(),
            Event::SettingChanged { .. } => {
                self.broadcast(&event);
                return;
            }
            Event::DeviceAdded(_) => return,
        }
        self.show(i);
    }

    /// Brings what a device shows in line with its connections, and tells
    /// subscribers what changed. A device that goes offline loses its battery
    /// without a word, as clients expect.
    fn show(&mut self, i: usize) {
        let entry = &mut self.devices[i];
        let online = entry.routes.iter().any(|r| r.online);
        let battery = online
            .then(|| entry.active().and_then(|r| r.battery.clone()))
            .flatten();
        let device = entry.status.info.id.clone();
        let mut events = Vec::new();
        if entry.status.online != online {
            entry.status.online = online;
            events.push(Event::DeviceOnline {
                device: device.clone(),
                online,
            });
        }
        if entry.status.battery != battery {
            entry.status.battery = battery.clone();
            if online {
                events.push(Event::BatteryChanged { device, battery });
            }
        }
        for event in events {
            self.broadcast(&event);
        }
    }

    fn on_line(&mut self, client: ClientId, line: &str) {
        let (id, result) = match parse_line(line) {
            Ok(Message::Request { id, method, params }) => {
                match Call::parse(&method, params) {
                    Ok(call) => match self.call(client, &id, call) {
                        Some(result) => (id, result),
                        None => return, // a worker will answer
                    },
                    Err(e) => (id, Err(e)),
                }
            }
            // Notifications and stray responses need no answer.
            Ok(_) => return,
            Err(e) => (Value::Null, Err(e)),
        };
        self.send(client, &Message::Response { id, result });
    }

    /// Answers a call, or returns `None` when it went to a device's worker.
    fn call(
        &mut self,
        client: ClientId,
        id: &Value,
        call: Call,
    ) -> Option<Result<Value, RpcError>> {
        let (device, op) = match call {
            Call::Hello(hello) => {
                return Some(negotiate(&hello).map(|()| {
                    json!(HelloResult {
                        daemon: "famulusd".into(),
                        version: env!("CARGO_PKG_VERSION").into(),
                        protocol: PROTOCOL,
                    })
                }));
            }
            Call::DevicesList => {
                let list: Vec<&DeviceStatus> = self.devices.iter().map(|d| &d.status).collect();
                return Some(Ok(json!(list)));
            }
            Call::InterfacesList => return Some(Ok(json!(self.interfaces))),
            Call::EventsSubscribe => {
                if let Some(state) = self.clients.get_mut(&client) {
                    state.subscribed = true;
                }
                return Some(Ok(json!(true)));
            }
            Call::DeviceSnapshot(p) => (p.device, Op::Snapshot),
            Call::DeviceProbe(p) => (p.device, Op::Probe),
            Call::SettingRead(p) => (p.device, Op::Read { setting: p.setting }),
            Call::SettingWrite(p) => (
                p.device,
                Op::Write {
                    setting: p.setting,
                    value: p.value,
                },
            ),
        };
        let unknown = || {
            Some(Err(RpcError::new(
                codes::UNKNOWN_DEVICE,
                format!("no device {device:?}"),
            )))
        };
        let Some(entry) = self.devices.iter().find(|d| d.status.info.id == device) else {
            return unknown();
        };
        let Some(worker) = entry.active().and_then(|r| self.workers.get(&r.interface)) else {
            return unknown();
        };
        self.next_request += 1;
        let request = self.next_request;
        let message = WorkerMsg::Request {
            request,
            device: device.clone(),
            op,
        };
        if worker.inbox.send(Inbound::Request(message)).is_err() {
            return unknown();
        }
        self.pending.insert(
            request,
            Pending {
                client,
                id: id.clone(),
                device,
                deadline: Instant::now() + self.timeout,
            },
        );
        None
    }

    fn send(&mut self, client: ClientId, message: &Message) {
        if let Some(state) = self.clients.get(&client)
            && state.outbox.send(message.to_line()).is_err()
        {
            self.clients.remove(&client);
        }
    }

    fn broadcast(&mut self, event: &Event) {
        let line = event.to_message().to_line();
        self.clients
            .retain(|_, state| !state.subscribed || state.outbox.send(line.clone()).is_ok());
    }

    fn flush(&mut self) {
        if let Err(e) = self.store.flush() {
            eprintln!("famulusd: can't write the device state: {e}");
        }
    }

    /// When the core next needs to wake up: a request deadline or a store write.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.pending
            .values()
            .map(|p| p.deadline)
            .chain(self.store.deadline())
            .min()
    }

    /// Does what's due at `now`: times out requests and writes the store.
    pub fn tick(&mut self, now: Instant) {
        let due: Vec<u64> = self
            .pending
            .iter()
            .filter(|(_, p)| p.deadline <= now)
            .map(|(request, _)| *request)
            .collect();
        for request in due {
            let Some(pending) = self.pending.remove(&request) else {
                continue;
            };
            let error = RpcError::new(
                codes::TIMEOUT,
                format!(
                    "{} didn't answer within {} s",
                    pending.device,
                    self.timeout.as_secs_f32()
                ),
            );
            self.send(
                pending.client,
                &Message::Response {
                    id: pending.id,
                    result: Err(error),
                },
            );
        }
        if self.store.deadline().is_some_and(|due| due <= now) {
            self.flush();
        }
    }
}

/// Runs the core until [`CoreEvent::Quit`] or until every sender is gone.
pub fn run<B: Backend>(mut core: Core<B>, events: Receiver<CoreEvent>) {
    core.rescan();
    // Set while hotplug events keep coming; the rescan waits for quiet.
    let mut rescan: Option<Instant> = None;
    loop {
        let deadline = rescan.into_iter().chain(core.next_deadline()).min();
        let event = match deadline {
            None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(deadline) => {
                events.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            }
        };
        match event {
            Ok(CoreEvent::Hotplug) => rescan = Some(Instant::now() + DEBOUNCE),
            Ok(event) => {
                if !core.handle(event) {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                core.flush();
                return;
            }
        }
        // After every event, not only on a timeout: a steady stream of events
        // mustn't hold back what's due.
        let now = Instant::now();
        if rescan.is_some_and(|due| due <= now) {
            rescan = None;
            core.rescan();
        }
        core.tick(now);
    }
}

#[cfg(test)]
#[path = "core_tests.rs"]
mod tests;
