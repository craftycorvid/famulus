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
        let ((), events) = self.with_session(io, |session, cx| session.start(cx));
        self.process(io, link, events);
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
        let result = self.handle(io, link, device, op);
        link.send(Report::Reply { request, result });
    }

    /// An input report nobody was waiting for.
    pub fn report(&mut self, io: &mut dyn Transport, link: &mut dyn Link, report: &[u8]) {
        let ((), events) = self.with_session(io, |session, cx| session.report(cx, report));
        self.process(io, link, events);
    }

    pub fn next_timer(&self) -> Option<Instant> {
        self.session.next_timer()
    }

    pub fn timer(&mut self, io: &mut dyn Transport, link: &mut dyn Link) {
        let ((), events) = self.with_session(io, |session, cx| session.timer(cx));
        self.process(io, link, events);
    }

    /// A value accepted through another of a device's connections: what the
    /// device's last-written and stored values now hold.
    pub fn stored(&mut self, device: &str, setting: &str, value: Value) {
        let Some(i) = self.index(device) else {
            return;
        };
        let device = &mut self.devices[i];
        let Some(spec) = device.desc.settings.iter().find(|s| s.id == setting) else {
            return;
        };
        if !spec.readable {
            device.values.insert(setting.into(), value.clone());
        }
        device.stored.insert(setting.into(), value);
    }

    /// The interface is going away: the session gets its last word with the
    /// device, then every device behind it is gone.
    pub fn stop(&mut self, io: &mut dyn Transport, link: &mut dyn Link) {
        // Whatever it reports now goes nowhere: its devices are going.
        let ((), _) = self.with_session(io, |session, cx| session.stop(cx));
        for device in self.devices.drain(..) {
            link.send(Report::Event(Event::DeviceRemoved {
                device: device.info.id,
            }));
        }
    }

    /// Calls the session with a fresh [`Cx`], returning what it reported.
    fn with_session<T>(
        &mut self,
        io: &mut dyn Transport,
        call: impl FnOnce(&mut dyn Session, &mut Cx) -> T,
    ) -> (T, Vec<SessionEvent>) {
        let mut events = Vec::new();
        let out = call(
            self.session.as_mut(),
            &mut Cx::new(io, &mut events, &mut self.unmatched),
        );
        (out, events)
    }

    fn index(&self, id: &str) -> Option<usize> {
        self.devices.iter().position(|d| d.info.id == id)
    }

    /// Gives the session one look at an offline device before a request is
    /// refused: the index of the device if it's online now.
    fn check(&mut self, io: &mut dyn Transport, link: &mut dyn Link, id: &str) -> Option<usize> {
        let key = self.devices[self.index(id)?].desc.key.clone();
        let ((), events) = self.with_session(io, |session, cx| session.check(cx, &key));
        self.process(io, link, events);
        self.index(id).filter(|&i| self.devices[i].online)
    }

    fn index_by_key(&self, key: &str) -> Option<usize> {
        self.devices.iter().position(|d| d.desc.key == key)
    }

    /// Handles what the session reported, then any reports nobody waited for,
    /// until nothing is left.
    fn process(&mut self, io: &mut dyn Transport, link: &mut dyn Link, events: Vec<SessionEvent>) {
        let mut queue: VecDeque<SessionEvent> = events.into();
        loop {
            while let Some(event) = queue.pop_front() {
                let more = self.on_event(io, link, event);
                queue.extend(more);
            }
            let Some(report) = self.unmatched.pop_front() else {
                return;
            };
            let ((), more) = self.with_session(io, |session, cx| session.report(cx, &report));
            queue.extend(more);
        }
    }

    /// One session event. Returns events the session reported meanwhile (while
    /// re-applying values).
    fn on_event(
        &mut self,
        io: &mut dyn Transport,
        link: &mut dyn Link,
        event: SessionEvent,
    ) -> Vec<SessionEvent> {
        match event {
            SessionEvent::Appeared(desc) => {
                let assigned = link.appeared(&desc);
                let mut values = Map::new();
                for spec in desc.settings.iter().filter(|s| !s.readable) {
                    if let Some(value) = assigned.stored.get(&spec.id) {
                        values.insert(spec.id.clone(), value.clone());
                    }
                }
                self.devices.push(Device {
                    info: assigned.info,
                    desc,
                    online: false,
                    battery: None,
                    values,
                    stored: assigned.stored,
                });
                Vec::new()
            }
            SessionEvent::Described(desc) => {
                if let Some(i) = self.index_by_key(&desc.key) {
                    let device = &mut self.devices[i];
                    device
                        .values
                        .retain(|id, _| desc.settings.iter().any(|s| s.id == *id));
                    for spec in desc.settings.iter().filter(|s| !s.readable) {
                        if let Some(value) = device.stored.get(&spec.id) {
                            device
                                .values
                                .entry(spec.id.clone())
                                .or_insert_with(|| value.clone());
                        }
                    }
                    device.desc = desc;
                }
                Vec::new()
            }
            SessionEvent::Gone { key } => {
                if let Some(i) = self.index_by_key(&key) {
                    let device = self.devices.remove(i);
                    link.send(Report::Event(Event::DeviceRemoved {
                        device: device.info.id,
                    }));
                }
                Vec::new()
            }
            SessionEvent::Online { key, values } => {
                let Some(i) = self.index_by_key(&key) else {
                    return Vec::new();
                };
                let device = &mut self.devices[i];
                for spec in device.desc.settings.iter().filter(|s| s.readable) {
                    match values.get(&spec.id) {
                        Some(value) => device.values.insert(spec.id.clone(), value.clone()),
                        None => device.values.remove(&spec.id),
                    };
                }
                let more = self.reapply(io, link, i);
                let device = &mut self.devices[i];
                device.online = true;
                link.send(Report::Event(Event::DeviceOnline {
                    device: device.info.id.clone(),
                    online: true,
                }));
                more
            }
            SessionEvent::Offline { key } => {
                if let Some(i) = self.index_by_key(&key) {
                    let device = &mut self.devices[i];
                    device.online = false;
                    device.battery = None;
                    link.send(Report::Event(Event::DeviceOnline {
                        device: device.info.id.clone(),
                        online: false,
                    }));
                }
                Vec::new()
            }
            SessionEvent::Battery { key, battery } => {
                if let Some(i) = self.index_by_key(&key) {
                    let device = &mut self.devices[i];
                    // Unknown while offline, whatever the session says.
                    if device.online && device.battery != battery {
                        device.battery = battery.clone();
                        link.send(Report::Event(Event::BatteryChanged {
                            device: device.info.id.clone(),
                            battery,
                        }));
                    }
                }
                Vec::new()
            }
            SessionEvent::SettingChanged {
                key,
                setting,
                value,
            } => {
                if let Some(i) = self.index_by_key(&key) {
                    let device = &mut self.devices[i];
                    if device.values.get(&setting) != Some(&value) {
                        device.values.insert(setting.clone(), value.clone());
                        link.send(Report::Event(Event::SettingChanged {
                            device: device.info.id.clone(),
                            setting,
                            value,
                        }));
                    }
                }
                Vec::new()
            }
        }
    }

    /// Re-applies a device's stored `host` values in the driver's order,
    /// skipping values it already reports, locked settings, and stored values
    /// that no longer fit their setting. A failure is logged; the stored value
    /// stays for next time.
    fn reapply(
        &mut self,
        io: &mut dyn Transport,
        link: &mut dyn Link,
        i: usize,
    ) -> Vec<SessionEvent> {
        let mut more = Vec::new();
        let specs: Vec<SettingSpec> = self.devices[i]
            .desc
            .settings
            .iter()
            .filter(|s| s.persistence == Persistence::Host && s.kind != Kind::Action)
            .cloned()
            .collect();
        for spec in specs {
            let device = &self.devices[i];
            let Some(stored) = device.stored.get(&spec.id).cloned() else {
                continue;
            };
            let Ok(stored) = spec.validate(&stored) else {
                eprintln!(
                    "famulusd: not re-applying {} to {}: the stored value {stored} no longer fits",
                    spec.id, device.info.id
                );
                continue;
            };
            // A write-only value can't be "already reported": it's always re-applied.
            let already = spec.readable && device.values.get(&spec.id) == Some(&stored);
            if already || lock(device, &spec).is_some() {
                continue;
            }
            let key = device.desc.key.clone();
            let (result, events) =
                self.with_session(io, |session, cx| session.write(cx, &key, &spec.id, &stored));
            more.extend(events);
            let device = &mut self.devices[i];
            match result {
                Ok(accepted) => {
                    device.values.insert(spec.id.clone(), accepted.clone());
                    link.send(Report::Event(Event::SettingChanged {
                        device: device.info.id.clone(),
                        setting: spec.id.clone(),
                        value: accepted,
                    }));
                }
                Err(e) => eprintln!(
                    "famulusd: couldn't re-apply {} to {}: {}",
                    spec.id,
                    device.info.id,
                    reason(&e)
                ),
            }
        }
        more
    }

    /// A setting's spec. An offline device may not have described its settings
    /// yet, so a setting it lacks gets its last look first: refused as offline
    /// if it stays so, as unknown if it wakes without the setting.
    fn find_setting(
        &mut self,
        io: &mut dyn Transport,
        link: &mut dyn Link,
        id: &str,
        i: usize,
        setting: &str,
    ) -> Result<(usize, SettingSpec), RpcError> {
        let device = &self.devices[i];
        match setting_spec(device, setting) {
            Ok(spec) => Ok((i, spec)),
            Err(unknown) if device.online => Err(unknown),
            Err(_) => {
                let refusal = offline(device);
                let i = self.check(io, link, id).ok_or(refusal)?;
                Ok((i, setting_spec(&self.devices[i], setting)?))
            }
        }
    }

    fn handle(
        &mut self,
        io: &mut dyn Transport,
        link: &mut dyn Link,
        id: &str,
        op: Op,
    ) -> Result<Value, RpcError> {
        let i = self
            .index(id)
            .ok_or_else(|| RpcError::new(codes::UNKNOWN_DEVICE, format!("no device {id:?}")))?;
        let key = self.devices[i].desc.key.clone();
        match op {
            Op::Snapshot => Ok(json!(snapshot(&self.devices[i]))),
            Op::Probe => {
                let (report, events) = self.with_session(io, |session, cx| session.probe(cx, &key));
                self.process(io, link, events);
                Ok(report)
            }
            Op::Read { setting } => {
                let (i, spec) = self.find_setting(io, link, id, i, &setting)?;
                let device = &self.devices[i];
                if !spec.readable {
                    return Ok(device.values.get(&setting).cloned().unwrap_or(Value::Null));
                }
                let i = if device.online {
                    i
                } else {
                    let refusal = offline(device);
                    self.check(io, link, id).ok_or(refusal)?
                };
                let (result, events) =
                    self.with_session(io, |session, cx| session.read(cx, &key, &setting));
                self.process(io, link, events);
                let value = result.map_err(|e| device_error(&self.devices[i], &e))?;
                let device = &mut self.devices[i];
                if device.values.get(&setting) != Some(&value) {
                    device.values.insert(setting.clone(), value.clone());
                    link.send(Report::Event(Event::SettingChanged {
                        device: id.into(),
                        setting,
                        value: value.clone(),
                    }));
                }
                Ok(value)
            }
            Op::Write { setting, value } => {
                let (i, spec) = self.find_setting(io, link, id, i, &setting)?;
                let value = spec.validate(&value).map_err(|reason| {
                    RpcError::new(
                        codes::INVALID_VALUE,
                        format!("invalid value for {}: {reason}", spec.label),
                    )
                    .with_data(json!(reason))
                })?;
                let device = &self.devices[i];
                if let Some((owner, held)) = lock(device, &spec) {
                    return Err(locked(device, &spec, &owner, held));
                }
                let i = if device.online {
                    i
                } else {
                    let refusal = offline(device);
                    self.check(io, link, id).ok_or(refusal)?
                };
                let (result, events) =
                    self.with_session(io, |session, cx| session.write(cx, &key, &setting, &value));
                self.process(io, link, events);
                let accepted = result.map_err(|e| device_error(&self.devices[i], &e))?;
                let device = &mut self.devices[i];
                if spec.kind != Kind::Action {
                    device.values.insert(setting.clone(), accepted.clone());
                    if spec.persistence == Persistence::Host || !spec.readable {
                        device.stored.insert(setting.clone(), accepted.clone());
                        link.send(Report::Store {
                            device: id.into(),
                            name: device.info.name.clone(),
                            setting: setting.clone(),
                            value: accepted.clone(),
                        });
                    }
                }
                link.send(Report::Event(Event::SettingChanged {
                    device: id.into(),
                    setting,
                    value: accepted.clone(),
                }));
                Ok(accepted)
            }
        }
    }
}

/// The setting that locks `spec` and the value it holds, if `spec` is locked.
/// A lock whose owner's value isn't known doesn't count: the device decides.
fn lock(device: &Device, spec: &SettingSpec) -> Option<(String, Value)> {
    let owner = spec.locked_by.as_ref()?;
    let held = device.values.get(owner)?;
    (!spec.unlocked_values.contains(held)).then(|| (owner.clone(), held.clone()))
}

fn setting_spec(device: &Device, setting: &str) -> Result<SettingSpec, RpcError> {
    device
        .desc
        .settings
        .iter()
        .find(|s| s.id == setting)
        .cloned()
        .ok_or_else(|| {
            RpcError::new(
                codes::UNKNOWN_SETTING,
                format!("{} has no setting {setting:?}", device.info.name),
            )
        })
}

fn locked(device: &Device, spec: &SettingSpec, owner: &str, held: Value) -> RpcError {
    let owner_spec = device.desc.settings.iter().find(|s| s.id == owner);
    let owner_label = owner_spec.map_or(owner, |s| s.label.as_str());
    let held_label = owner_spec
        .and_then(|s| s.choice_label(&held))
        .map_or_else(|| held.to_string(), str::to_owned);
    RpcError::new(
        codes::LOCKED,
        format!(
            "{} is locked while {owner_label} is {held_label}",
            spec.label
        ),
    )
    .with_data(json!({"locked_by": owner, "value": held}))
}

fn offline(device: &Device) -> RpcError {
    RpcError::new(codes::OFFLINE, format!("{} is offline", device.info.name))
}

fn reason(e: &DriverError) -> String {
    match e {
        DriverError::Offline => "the device is offline".into(),
        DriverError::Rejected(reason) | DriverError::Invalid(reason) => reason.clone(),
    }
}

fn device_error(device: &Device, e: &DriverError) -> RpcError {
    match e {
        DriverError::Offline => offline(device),
        DriverError::Rejected(why) => {
            RpcError::new(codes::DEVICE_ERROR, format!("{}: {why}", device.info.name))
                .with_data(json!(why))
        }
        DriverError::Invalid(why) => {
            RpcError::new(codes::INVALID_VALUE, format!("invalid value: {why}"))
                .with_data(json!(why))
        }
    }
}

fn snapshot(device: &Device) -> Snapshot {
    Snapshot {
        status: famulus_model::DeviceStatus {
            info: device.info.clone(),
            online: device.online,
            battery: device.battery.clone(),
        },
        details: device.desc.details.clone(),
        settings: device.desc.settings.clone(),
        values: device
            .desc
            .settings
            .iter()
            .map(|s| {
                let value = device.values.get(&s.id).cloned().unwrap_or(Value::Null);
                (s.id.clone(), value)
            })
            .collect(),
    }
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
