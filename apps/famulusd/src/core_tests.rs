// SPDX-License-Identifier: GPL-3.0-or-later
//! The daemon core, driven with a fake backend and fake drivers. The workers
//! are real threads; the core runs on the test's thread, which hands it what
//! the workers report.

use super::*;
use crate::store::{FILE, QUIET};
use crate::worker::{self, CoreLink};
use famulus_drivers::{Cx, DeviceDesc, Driver, DriverError, Session, SessionEvent};
use famulus_hid::{Found, Port};
use famulus_ipc::{Event, Message, codes, parse_line};
use famulus_model::{
    Battery, BatteryState, DeviceKind, Group, HidInterface, Kind, Persistence, SettingSpec,
    SupportLevel,
};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;

const PATIENCE: Duration = Duration::from_secs(5);

fn found(id: &str, vendor_id: u16) -> Found {
    Found {
        info: HidInterface {
            id: id.into(),
            vendor_id,
            product_id: 0x0001,
            interface_number: 2,
            usage_page: 0xff00,
            usage: 1,
            manufacturer: "Maker".into(),
            product: format!("Device {id}"),
        },
        path: format!("/dev/{id}"),
    }
}

/// The interfaces "present", and what the core asked of them.
#[derive(Clone, Default)]
struct World {
    present: Arc<Mutex<Vec<Found>>>,
    scans: Arc<AtomicUsize>,
    started: Arc<Mutex<Vec<String>>>,
    refuse: Arc<Mutex<Vec<String>>>,
}

impl World {
    fn with(interfaces: &[(&str, u16)]) -> Self {
        let world = World::default();
        world.set(interfaces);
        world
    }

    fn set(&self, interfaces: &[(&str, u16)]) {
        *self.present.lock().unwrap() = interfaces
            .iter()
            .map(|(id, vendor)| found(id, *vendor))
            .collect();
    }

    fn started(&self) -> Vec<String> {
        self.started.lock().unwrap().clone()
    }
}

impl Backend for World {
    fn scan(&mut self) -> Result<Vec<Found>, String> {
        self.scans.fetch_add(1, Ordering::SeqCst);
        Ok(self.present.lock().unwrap().clone())
    }

    fn start(
        &mut self,
        found: &Found,
        session: Box<dyn Session>,
        link: CoreLink,
    ) -> Result<worker::Inbox, String> {
        self.started.lock().unwrap().push(found.info.id.clone());
        if self.refuse.lock().unwrap().contains(&found.info.id) {
            return Err("permission denied".into());
        }
        let (tx, rx) = mpsc::channel();
        worker::spawn(Port::new(rx, None, None), session, link).map_err(|e| e.to_string())?;
        Ok(tx)
    }
}

/// Claims interfaces of its vendors. Each interface has one device, keyed by
/// the interface id, or "same" for every interface when `same_key`.
struct FakeDriver {
    name: &'static str,
    vendors: &'static [u16],
    same_key: bool,
    /// A write to "slow" waits until the test sends on (or drops) this gate's sender.
    gate: Arc<Mutex<Receiver<()>>>,
}

fn driver(name: &'static str, vendors: &'static [u16]) -> &'static FakeDriver {
    fake_driver(name, vendors, false).0
}

fn fake_driver(
    name: &'static str,
    vendors: &'static [u16],
    same_key: bool,
) -> (&'static FakeDriver, Sender<()>) {
    let (open, gate) = mpsc::channel();
    let driver = Box::leak(Box::new(FakeDriver {
        name,
        vendors,
        same_key,
        gate: Arc::new(Mutex::new(gate)),
    }));
    (driver, open)
}

impl Driver for FakeDriver {
    fn name(&self) -> &'static str {
        self.name
    }

    fn claims(&self, interface: &HidInterface) -> bool {
        self.vendors.contains(&interface.vendor_id)
    }

    fn start(&self, interface: &HidInterface) -> Box<dyn Session> {
        let key = if self.same_key {
            "same".to_string()
        } else {
            interface.id.clone()
        };
        Box::new(FakeSession {
            key,
            values: Map::from_iter([("t".to_string(), json!(false)), ("slow".into(), json!(0))]),
            gate: self.gate.clone(),
        })
    }
}

struct FakeSession {
    key: String,
    values: Map<String, Value>,
    gate: Arc<Mutex<Receiver<()>>>,
}

fn settings() -> Vec<SettingSpec> {
    vec![
        SettingSpec::new("t", "Toggle", Kind::Toggle, Group::Other).persistence(Persistence::Host),
        SettingSpec::new("slow", "Slow", Kind::Range, Group::Other),
    ]
}

impl Session for FakeSession {
    fn start(&mut self, cx: &mut Cx) {
        cx.emit(SessionEvent::Appeared(DeviceDesc {
            key: self.key.clone(),
            name: format!("Fake {}", self.key),
            kind: DeviceKind::Mouse,
            support: SupportLevel::Untested,
            via: None,
            connection: None,
            details: Vec::new(),
            settings: settings(),
        }));
        cx.emit(SessionEvent::Online {
            key: self.key.clone(),
            values: self.values.clone(),
        });
        cx.emit(SessionEvent::Battery {
            key: self.key.clone(),
            battery: Some(Battery {
                level: Some(50),
                state: BatteryState::Discharging,
                voltage_mv: None,
            }),
        });
    }

    fn read(&mut self, _cx: &mut Cx, _key: &str, setting: &str) -> Result<Value, DriverError> {
        Ok(self.values.get(setting).cloned().unwrap_or(Value::Null))
    }

    fn write(
        &mut self,
        _cx: &mut Cx,
        _key: &str,
        setting: &str,
        value: &Value,
    ) -> Result<Value, DriverError> {
        if setting == "slow" {
            let _ = self.gate.lock().unwrap().recv();
        }
        self.values.insert(setting.into(), value.clone());
        Ok(value.clone())
    }

    fn probe(&mut self, _cx: &mut Cx, key: &str) -> Value {
        json!({"probed": key})
    }
}

/// A fresh directory under the system's temporary directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "famulusd-core-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Rig {
    core: Core<World>,
    /// What workers report to the core.
    inbox: Receiver<CoreEvent>,
    /// A sender to the same channel, for `run`.
    tx: Sender<CoreEvent>,
    world: World,
    counts: Arc<Mutex<Vec<usize>>>,
}

struct TestClient {
    id: ClientId,
    outbox: Receiver<String>,
    seen: Vec<Message>,
}

impl Rig {
    fn new(world: &World, drivers: Vec<&'static dyn Driver>, store: Store) -> Rig {
        let (tx, inbox) = mpsc::channel();
        let counts = Arc::new(Mutex::new(Vec::new()));
        let seen = counts.clone();
        let core = Core::new(
            world.clone(),
            drivers,
            store,
            tx.clone(),
            Box::new(move |n| seen.lock().unwrap().push(n)),
        );
        Rig {
            core,
            inbox,
            tx,
            world: world.clone(),
            counts,
        }
    }

    /// Handles what the workers report until `done` holds.
    fn pump_until(&mut self, what: &str, mut done: impl FnMut(&mut Rig) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !done(self) {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.inbox.recv_timeout(left) {
                Ok(event) => assert!(self.core.handle(event)),
                Err(RecvTimeoutError::Timeout) => panic!("timed out waiting for {what}"),
                Err(RecvTimeoutError::Disconnected) => unreachable!("the rig holds a sender"),
            }
        }
    }

    /// Lets the workers settle: handles whatever arrives within a moment.
    fn settle(&mut self) {
        while let Ok(event) = self.inbox.recv_timeout(Duration::from_millis(100)) {
            assert!(self.core.handle(event));
        }
    }

    fn connect(&mut self, id: ClientId) -> TestClient {
        let (tx, outbox) = mpsc::channel();
        assert!(self.core.handle(CoreEvent::Connected {
            client: id,
            outbox: tx
        }));
        TestClient {
            id,
            outbox,
            seen: Vec::new(),
        }
    }

    fn send(&mut self, client: &TestClient, rpc_id: u64, method: &str, params: Value) {
        let line = Message::Request {
            id: json!(rpc_id),
            method: method.into(),
            params,
        }
        .to_line();
        assert!(self.core.handle(CoreEvent::Line {
            client: client.id,
            line: line.trim_end().into(),
        }));
    }

    /// The response to `rpc_id`, handling worker reports until it comes.
    fn response(&mut self, client: &mut TestClient, rpc_id: u64) -> Result<Value, RpcError> {
        let mut found = None;
        self.pump_until("a response", |_| {
            client.read();
            found = client.take_response(rpc_id);
            found.is_some()
        });
        found.unwrap()
    }

    fn request(
        &mut self,
        client: &mut TestClient,
        rpc_id: u64,
        method: &str,
        params: Value,
    ) -> Result<Value, RpcError> {
        self.send(client, rpc_id, method, params);
        self.response(client, rpc_id)
    }

    /// Rescans and waits until `n` devices are online.
    fn start(&mut self, n: usize) {
        self.core.rescan();
        self.pump_until("devices online", |rig| {
            rig.core.devices.iter().filter(|d| d.status.online).count() == n
        });
    }

    fn device_ids(&self) -> Vec<String> {
        self.core
            .devices
            .iter()
            .map(|d| d.status.info.id.clone())
            .collect()
    }
}

impl TestClient {
    fn read(&mut self) {
        for line in self.outbox.try_iter() {
            self.seen.push(parse_line(line.trim_end()).unwrap());
        }
    }

    fn take_response(&mut self, rpc_id: u64) -> Option<Result<Value, RpcError>> {
        let i = self
            .seen
            .iter()
            .position(|m| matches!(m, Message::Response { id, .. } if *id == json!(rpc_id)))?;
        match self.seen.remove(i) {
            Message::Response { result, .. } => Some(result),
            _ => unreachable!(),
        }
    }

    fn events(&mut self) -> Vec<Event> {
        self.read();
        let events = self.seen.iter().filter_map(Event::from_message).collect();
        self.seen.retain(|m| Event::from_message(m).is_none());
        events
    }
}

// Claiming interfaces

#[test]
fn only_claimed_interfaces_are_opened_and_the_first_claim_wins() {
    let world = World::with(&[("a", 0xa), ("b", 0xb), ("c", 0xc)]);
    let alpha = driver("alpha", &[0xa]);
    let beta = driver("beta", &[0xa, 0xb]);
    let mut rig = Rig::new(&world, vec![alpha, beta], Store::memory());
    rig.start(2);
    assert_eq!(rig.world.started(), ["a", "b"], "c is never opened");
    assert_eq!(rig.device_ids(), ["alpha:a", "beta:b"]);

    let mut client = rig.connect(1);
    let list = rig
        .request(&mut client, 1, "interfaces.list", Value::Null)
        .unwrap();
    let claims: Vec<(&str, &str, &Value)> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["id"].as_str().unwrap(),
                i["status"].as_str().unwrap(),
                &i["driver"],
            )
        })
        .collect();
    assert_eq!(
        claims,
        [
            ("a", "claimed", &json!("alpha")),
            ("b", "claimed", &json!("beta")),
            ("c", "unclaimed", &Value::Null),
        ]
    );
}

#[test]
fn an_interface_that_cant_be_opened_says_why() {
    let world = World::with(&[("a", 0xa)]);
    world.refuse.lock().unwrap().push("a".into());
    let mut rig = Rig::new(&world, vec![driver("alpha", &[0xa])], Store::memory());
    rig.core.rescan();
    let mut client = rig.connect(1);
    let list = rig
        .request(&mut client, 1, "interfaces.list", Value::Null)
        .unwrap();
    assert_eq!(list[0]["status"], json!("failed"));
    assert_eq!(list[0]["driver"], json!("alpha"));
    assert_eq!(list[0]["error"], json!("permission denied"));
    assert!(rig.core.devices.is_empty());
}

#[test]
fn devices_are_listed_with_online_state_and_battery() {
    let world = World::with(&[("a", 0xa)]);
    let mut rig = Rig::new(&world, vec![driver("alpha", &[0xa])], Store::memory());
    rig.start(1);
    rig.settle();
    let mut client = rig.connect(1);
    let list = rig
        .request(&mut client, 1, "devices.list", Value::Null)
        .unwrap();
    assert_eq!(list[0]["id"], json!("alpha:a"));
    assert_eq!(list[0]["name"], json!("Fake a"));
    assert_eq!(list[0]["driver"], json!("alpha"));
    assert_eq!(list[0]["online"], json!(true));
    assert_eq!(list[0]["battery"]["level"], json!(50));
    assert_eq!(*rig.counts.lock().unwrap().last().unwrap(), 1);
}

#[test]
fn identical_devices_get_numbered_ids() {
    let world = World::with(&[("a", 0xa), ("b", 0xa), ("c", 0xa)]);
    let (same, _gate) = fake_driver("same", &[0xa], true);
    let mut rig = Rig::new(&world, vec![same], Store::memory());
    rig.start(3);
    let mut ids = rig.device_ids();
    ids.sort();
    assert_eq!(ids, ["same:same", "same:same#2", "same:same#3"]);
}

#[test]
fn a_removed_interfaces_devices_are_reported_gone() {
    let world = World::with(&[("a", 0xa), ("b", 0xa)]);
    let mut rig = Rig::new(&world, vec![driver("alpha", &[0xa])], Store::memory());
    rig.start(2);
    let mut client = rig.connect(1);
    rig.request(&mut client, 1, "events.subscribe", Value::Null)
        .unwrap();

    world.set(&[("b", 0xa)]);
    rig.core.rescan();
    rig.pump_until("a removed", |rig| rig.core.devices.len() == 1);
    assert_eq!(
        client.events(),
        [Event::DeviceRemoved {
            device: "alpha:a".into()
        }]
    );
    assert_eq!(rig.device_ids(), ["alpha:b"]);
    assert_eq!(
        *rig.counts.lock().unwrap().last().unwrap(),
        1,
        "the tray follows"
    );
}

#[test]
fn an_interface_that_comes_back_gets_its_id_back() {
    let world = World::with(&[("a", 0xa)]);
    let (alpha, gate) = fake_driver("alpha", &[0xa], false);
    let mut rig = Rig::new(&world, vec![alpha], Store::memory());
    rig.start(1);
    let mut client = rig.connect(1);
    // Keep the old worker busy, so it hears Stop only after the interface
    // is back with a new worker.
    let slow = json!({"device": "alpha:a", "setting": "slow", "value": 5});
    rig.send(&client, 1, "setting.write", slow);
    world.set(&[]);
    rig.core.rescan();
    assert!(rig.device_ids().is_empty(), "gone at once");
    world.set(&[("a", 0xa)]);
    rig.core.rescan();
    rig.pump_until("the device back online", |rig| {
        rig.core.devices.iter().any(|d| d.status.online)
    });

    // The old worker's last words name the same id; they must not touch
    // the new worker's device.
    gate.send(()).unwrap();
    rig.settle();
    assert_eq!(rig.world.started(), ["a", "a"]);
    assert_eq!(rig.device_ids(), ["alpha:a"]);
    assert!(rig.core.devices[0].status.online);
    assert_eq!(
        rig.request(
            &mut client,
            2,
            "setting.read",
            json!({"device": "alpha:a", "setting": "slow"})
        ),
        Ok(json!(0)),
        "the new device, which was never written"
    );
}

#[test]
fn subscribers_hear_devices_come_and_go_and_bystanders_hear_nothing() {
    let world = World::with(&[]);
    let mut rig = Rig::new(&world, vec![driver("alpha", &[0xa])], Store::memory());
    rig.core.rescan();
    let mut listener = rig.connect(1);
    let mut bystander = rig.connect(2);
    rig.request(&mut listener, 1, "events.subscribe", Value::Null)
        .unwrap();

    world.set(&[("a", 0xa)]);
    rig.start(1);
    rig.settle();
    let events = listener.events();
    assert!(
        matches!(&events[0], Event::DeviceAdded(d) if d.info.id == "alpha:a" && !d.online),
        "{events:?}"
    );
    assert!(events.contains(&Event::DeviceOnline {
        device: "alpha:a".into(),
        online: true
    }));
    assert!(bystander.events().is_empty());
}

#[test]
fn an_unchanged_rescan_starts_nothing() {
    let world = World::with(&[("a", 0xa)]);
    let mut rig = Rig::new(&world, vec![driver("alpha", &[0xa])], Store::memory());
    rig.start(1);
    rig.core.rescan();
    rig.settle();
    assert_eq!(rig.world.started(), ["a"]);
    assert_eq!(rig.device_ids(), ["alpha:a"]);
}

#[test]
fn the_tray_counts_devices() {
    let world = World::with(&[("a", 0xa), ("z", 0xc)]);
    let mut rig = Rig::new(&world, vec![driver("alpha", &[0xa])], Store::memory());
    rig.core.rescan();
    assert_eq!(*rig.counts.lock().unwrap(), [0], "told once at start-up");
    rig.pump_until("a device", |rig| rig.counts.lock().unwrap().len() == 2);
    assert_eq!(
        *rig.counts.lock().unwrap(),
        [0, 1],
        "the unclaimed interface isn't counted"
    );
}

// Requests

#[test]
fn requests_go_to_the_devices_worker() {
    let world = World::with(&[("a", 0xa)]);
    let mut rig = Rig::new(&world, vec![driver("alpha", &[0xa])], Store::memory());
    rig.start(1);
    let mut client = rig.connect(1);
    rig.request(&mut client, 1, "events.subscribe", Value::Null)
        .unwrap();

    let write = json!({"device": "alpha:a", "setting": "t", "value": true});
    assert_eq!(
        rig.request(&mut client, 2, "setting.write", write),
        Ok(json!(true))
    );
    let read = json!({"device": "alpha:a", "setting": "t"});
    assert_eq!(
        rig.request(&mut client, 3, "setting.read", read),
        Ok(json!(true))
    );
    let snapshot = rig
        .request(
            &mut client,
            4,
            "device.snapshot",
            json!({"device": "alpha:a"}),
        )
        .unwrap();
    assert_eq!(snapshot["values"]["t"], json!(true));
    assert_eq!(snapshot["settings"][0]["id"], json!("t"));
    assert_eq!(
        rig.request(&mut client, 5, "device.probe", json!({"device": "alpha:a"})),
        Ok(json!({"probed": "a"}))
    );
    assert!(client.events().contains(&Event::SettingChanged {
        device: "alpha:a".into(),
        setting: "t".into(),
        value: json!(true)
    }));
}

#[test]
fn errors_from_the_device_manager_reach_the_client_with_their_data() {
    let world = World::with(&[("a", 0xa)]);
    let mut rig = Rig::new(&world, vec![driver("alpha", &[0xa])], Store::memory());
    rig.start(1);
    let mut client = rig.connect(1);
    let bad = json!({"device": "alpha:a", "setting": "t", "value": "maybe"});
    let err = rig
        .request(&mut client, 1, "setting.write", bad)
        .unwrap_err();
    assert_eq!(err.code, codes::INVALID_VALUE);
    assert!(err.data.is_some());
}

#[test]
fn an_unknown_device_is_refused_at_once() {
    let world = World::with(&[]);
    let mut rig = Rig::new(&world, vec![], Store::memory());
    let mut client = rig.connect(1);
    for (method, params) in [
        ("device.snapshot", json!({"device": "nope"})),
        ("setting.read", json!({"device": "nope", "setting": "t"})),
        (
            "setting.write",
            json!({"device": "nope", "setting": "t", "value": 1}),
        ),
        ("device.probe", json!({"device": "nope"})),
    ] {
        rig.send(&client, 1, method, params);
        client.read();
        assert_eq!(
            client
                .take_response(1)
                .expect("answered at once")
                .unwrap_err()
                .code,
            codes::UNKNOWN_DEVICE,
            "{method}"
        );
    }
}

#[test]
fn a_stalled_device_holds_up_nobody_and_its_request_times_out() {
    let world = World::with(&[("a", 0xa), ("b", 0xb)]);
    let (stalling, gate) = fake_driver("stall", &[0xa], false);
    let mut rig = Rig::new(
        &world,
        vec![stalling, driver("alpha", &[0xb])],
        Store::memory(),
    );
    rig.core.set_timeout(Duration::from_millis(300));
    rig.start(2);
    let mut client = rig.connect(1);

    let slow = json!({"device": "stall:a", "setting": "slow", "value": 5});
    rig.send(&client, 1, "setting.write", slow);
    let sent = Instant::now();
    // The other device answers while the first one's session is stuck.
    assert!(
        rig.request(
            &mut client,
            2,
            "device.snapshot",
            json!({"device": "alpha:b"})
        )
        .is_ok()
    );
    client.read();
    assert!(client.take_response(1).is_none(), "still waiting");

    let deadline = rig
        .core
        .next_deadline()
        .expect("a deadline while a request waits");
    assert!(deadline >= sent + Duration::from_millis(300) - Duration::from_millis(50));
    rig.core.tick(deadline);
    client.read();
    let err = client
        .take_response(1)
        .expect("answered by the core")
        .unwrap_err();
    assert_eq!(err.code, codes::TIMEOUT);
    assert_eq!(rig.core.next_deadline(), None, "nothing left waiting");

    // The late reply, once the device unsticks, isn't sent twice.
    gate.send(()).unwrap();
    rig.settle();
    client.read();
    assert!(client.take_response(1).is_none());
}

// The store

#[test]
fn accepted_values_are_stored_once_changes_are_quiet_and_on_quit() {
    let dir = TempDir::new();
    let world = World::with(&[("a", 0xa)]);
    let mut rig = Rig::new(&world, vec![driver("alpha", &[0xa])], Store::open(&dir.0));
    rig.start(1);
    let mut client = rig.connect(1);
    for (n, value) in [(1, true), (2, false), (3, true)] {
        let write = json!({"device": "alpha:a", "setting": "t", "value": value});
        rig.request(&mut client, n, "setting.write", write).unwrap();
    }
    let due = rig.core.next_deadline().expect("a store write is due");
    assert!(due <= Instant::now() + QUIET);
    let file = dir.0.join(FILE);
    rig.core.tick(due - Duration::from_millis(1));
    assert!(!file.exists(), "not before the quiet second");
    rig.core.tick(due);
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(stored["devices"]["alpha:a"]["values"], json!({"t": true}));
    assert_eq!(stored["devices"]["alpha:a"]["name"], json!("Fake a"));
    assert_eq!(rig.core.next_deadline(), None);

    let write = json!({"device": "alpha:a", "setting": "t", "value": false});
    rig.request(&mut client, 4, "setting.write", write).unwrap();
    assert!(!rig.core.handle(CoreEvent::Quit));
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(
        stored["devices"]["alpha:a"]["values"],
        json!({"t": false}),
        "written on Quit"
    );
}

#[test]
fn a_device_gets_its_stored_values_when_it_appears() {
    let dir = TempDir::new();
    std::fs::write(
        dir.0.join(FILE),
        r#"{"version":1,"devices":{"alpha:a":{"name":"Fake a","values":{"t":true}}}}"#,
    )
    .unwrap();
    let world = World::with(&[("a", 0xa)]);
    let mut rig = Rig::new(&world, vec![driver("alpha", &[0xa])], Store::open(&dir.0));
    rig.start(1);
    let mut client = rig.connect(1);
    let snapshot = rig
        .request(
            &mut client,
            1,
            "device.snapshot",
            json!({"device": "alpha:a"}),
        )
        .unwrap();
    assert_eq!(snapshot["values"]["t"], json!(true), "re-applied");
}

// Clients

#[test]
fn hello_answers_with_the_daemon_and_protocol() {
    let mut rig = Rig::new(&World::default(), vec![], Store::memory());
    let mut client = rig.connect(1);
    let hello = rig
        .request(
            &mut client,
            1,
            "hello",
            json!({"client": "t", "protocol": famulus_ipc::PROTOCOL}),
        )
        .unwrap();
    assert_eq!(hello["daemon"], json!("famulusd"));
    assert_eq!(hello["version"], json!(env!("CARGO_PKG_VERSION")));
    assert_eq!(hello["protocol"], json!(1));
}

#[test]
fn protocol_errors_are_answered_and_the_connection_survives() {
    let mut rig = Rig::new(&World::default(), vec![], Store::memory());
    let mut client = rig.connect(1);
    assert!(rig.core.handle(CoreEvent::Line {
        client: 1,
        line: "{oops".into()
    }));
    client.read();
    let Some(Message::Response { id, result: Err(e) }) = client.seen.pop() else {
        panic!("expected an error response");
    };
    assert_eq!((id, e.code), (Value::Null, codes::PARSE_ERROR));
    assert_eq!(
        rig.request(&mut client, 5, "nope", Value::Null)
            .unwrap_err()
            .code,
        codes::METHOD_NOT_FOUND
    );
    let mismatch = rig.request(
        &mut client,
        6,
        "hello",
        json!({"client": "t", "protocol": 0}),
    );
    assert_eq!(mismatch.unwrap_err().code, codes::PROTOCOL_MISMATCH);
    // Notifications from clients need no answer.
    assert!(rig.core.handle(CoreEvent::Line {
        client: 1,
        line: r#"{"jsonrpc":"2.0","method":"whatever"}"#.into()
    }));
    client.read();
    assert!(client.seen.is_empty());
    assert_eq!(
        rig.request(&mut client, 7, "devices.list", Value::Null),
        Ok(json!([]))
    );
}

#[test]
fn disconnected_clients_are_forgotten() {
    let world = World::with(&[("a", 0xa)]);
    let mut rig = Rig::new(&world, vec![driver("alpha", &[0xa])], Store::memory());
    let mut client = rig.connect(1);
    rig.request(&mut client, 1, "events.subscribe", Value::Null)
        .unwrap();
    assert!(rig.core.handle(CoreEvent::Disconnected { client: 1 }));
    rig.start(1);
    assert!(client.outbox.try_recv().is_err(), "the outbox was dropped");
}

// The loop

#[test]
fn the_loop_coalesces_a_burst_of_hotplug_events_into_one_scan() {
    let world = World::with(&[]);
    let rig = Rig::new(&world, vec![], Store::memory());
    let (core, rx, tx) = (rig.core, rig.inbox, rig.tx);
    let looping = thread::spawn(move || run(core, rx));
    for _ in 0..5 {
        tx.send(CoreEvent::Hotplug).unwrap();
        thread::sleep(Duration::from_millis(20));
    }
    thread::sleep(DEBOUNCE + Duration::from_millis(300));
    assert_eq!(
        world.scans.load(Ordering::SeqCst),
        2,
        "the start-up scan plus one"
    );
    tx.send(CoreEvent::Quit).unwrap();
    looping.join().unwrap();
}

#[test]
fn requests_are_answered_during_the_quiet_period() {
    let world = World::with(&[]);
    let rig = Rig::new(&world, vec![], Store::memory());
    let (core, rx, tx) = (rig.core, rig.inbox, rig.tx);
    let looping = thread::spawn(move || run(core, rx));
    let (out_tx, outbox) = mpsc::channel();
    tx.send(CoreEvent::Connected {
        client: 1,
        outbox: out_tx,
    })
    .unwrap();
    tx.send(CoreEvent::Hotplug).unwrap();
    let line = Message::Request {
        id: json!(1),
        method: "devices.list".into(),
        params: Value::Null,
    }
    .to_line();
    tx.send(CoreEvent::Line { client: 1, line }).unwrap();
    let reply = outbox
        .recv_timeout(DEBOUNCE / 2)
        .expect("answered before the debounce ends");
    assert!(reply.contains("\"result\""));
    tx.send(CoreEvent::Quit).unwrap();
    looping.join().unwrap();
}

#[test]
fn the_loop_times_requests_out_by_itself() {
    let world = World::with(&[("a", 0xa)]);
    let (stalling, _gate) = fake_driver("stall", &[0xa], false);
    let mut rig = Rig::new(&world, vec![stalling], Store::memory());
    rig.core.set_timeout(Duration::from_millis(200));
    rig.start(1);
    let (core, rx, tx) = (rig.core, rig.inbox, rig.tx);
    let looping = thread::spawn(move || run(core, rx));
    let (out_tx, outbox) = mpsc::channel();
    tx.send(CoreEvent::Connected {
        client: 1,
        outbox: out_tx,
    })
    .unwrap();
    let line = Message::Request {
        id: json!(1),
        method: "setting.write".into(),
        params: json!({"device": "stall:a", "setting": "slow", "value": 1}),
    }
    .to_line();
    tx.send(CoreEvent::Line { client: 1, line }).unwrap();
    let reply = outbox.recv_timeout(PATIENCE).expect("the timeout answers");
    assert!(reply.contains("-32016"), "{reply}");
    tx.send(CoreEvent::Quit).unwrap();
    looping.join().unwrap();
}

#[test]
fn a_flood_of_requests_doesnt_hold_back_a_timeout() {
    let world = World::with(&[("a", 0xa)]);
    let (stalling, _gate) = fake_driver("stall", &[0xa], false);
    let mut rig = Rig::new(&world, vec![stalling], Store::memory());
    rig.core.set_timeout(Duration::from_millis(50));
    rig.start(1);
    let (core, rx, tx) = (rig.core, rig.inbox, rig.tx);
    let (out_tx, outbox) = mpsc::channel();
    tx.send(CoreEvent::Connected {
        client: 1,
        outbox: out_tx,
    })
    .unwrap();
    let line = |id: u64, method: &str, params: Value| CoreEvent::Line {
        client: 1,
        line: Message::Request {
            id: json!(id),
            method: method.into(),
            params,
        }
        .to_line(),
    };
    let slow = json!({"device": "stall:a", "setting": "slow", "value": 1});
    tx.send(line(0, "setting.write", slow)).unwrap();
    // Far more than the core gets through in 50 ms: it is never idle long
    // enough to time out while waiting for the next event.
    const FLOOD: u64 = 100_000;
    for n in 1..=FLOOD {
        tx.send(line(n, "devices.list", Value::Null)).unwrap();
    }
    let looping = thread::spawn(move || run(core, rx));
    let mut answered_first = 0;
    loop {
        let reply = outbox.recv_timeout(PATIENCE).expect("answered");
        if reply.contains("-32016") {
            break;
        }
        answered_first += 1;
    }
    assert!(
        answered_first < FLOOD,
        "the timeout waited for the whole flood"
    );
    tx.send(CoreEvent::Quit).unwrap();
    looping.join().unwrap();
}
