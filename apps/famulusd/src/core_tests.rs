// SPDX-License-Identifier: GPL-3.0-or-later
//! The daemon core, driven with a fake scanner: no OS, no sockets.

use super::*;
use famulus_hid::Found;
use famulus_ipc::{Event, Message, codes, parse_line};
use famulus_model::HidInterface;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

fn found(id: &str) -> Found {
    Found {
        info: HidInterface {
            id: id.into(),
            vendor_id: 0x046d,
            product_id: 0xc54d,
            interface_number: 2,
            usage_page: 0xff00,
            usage: 1,
            manufacturer: "Logitech".into(),
            product: format!("Device {id}"),
        },
        path: format!("/dev/{id}"),
    }
}

/// The devices "present", and counters the tests can watch.
#[derive(Clone, Default)]
struct World {
    present: Arc<Mutex<Vec<Found>>>,
    scans: Arc<AtomicUsize>,
    open: Arc<AtomicUsize>,
}

impl World {
    fn with(ids: &[&str]) -> Self {
        let world = World::default();
        world.set(ids);
        world
    }
    fn set(&self, ids: &[&str]) {
        *self.present.lock().unwrap() = ids.iter().map(|id| found(id)).collect();
    }
}

struct Token(Arc<AtomicUsize>);

impl Drop for Token {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Scanner for World {
    type Handle = Token;
    fn scan(&mut self) -> Result<Vec<Found>, String> {
        self.scans.fetch_add(1, Ordering::SeqCst);
        Ok(self.present.lock().unwrap().clone())
    }
    fn open(&mut self, _found: &Found) -> Result<Token, String> {
        self.open.fetch_add(1, Ordering::SeqCst);
        Ok(Token(self.open.clone()))
    }
}

fn core(world: &World) -> (Core<World>, Arc<Mutex<Vec<usize>>>) {
    let counts = Arc::new(Mutex::new(Vec::new()));
    let seen = counts.clone();
    let core = Core::new(
        world.clone(),
        Box::new(move |n| seen.lock().unwrap().push(n)),
    );
    (core, counts)
}

fn connect(core: &mut Core<World>, client: ClientId) -> Receiver<String> {
    let (tx, rx) = mpsc::channel();
    assert!(core.handle(CoreEvent::Connected { client, outbox: tx }));
    rx
}

fn send(core: &mut Core<World>, client: ClientId, line: &str) {
    assert!(core.handle(CoreEvent::Line {
        client,
        line: line.into()
    }));
}

fn request(
    core: &mut Core<World>,
    client: ClientId,
    outbox: &Receiver<String>,
    id: u64,
    method: &str,
    params: Value,
) -> Result<Value, (i64, Value)> {
    let line = Message::Request {
        id: json!(id),
        method: method.into(),
        params,
    }
    .to_line();
    send(core, client, line.trim_end());
    match parse_line(outbox.try_recv().expect("a response").trim_end()).unwrap() {
        Message::Response { id: got, result } => {
            assert_eq!(got, json!(id));
            result.map_err(|e| (e.code, got))
        }
        other => panic!("expected a response, got {other:?}"),
    }
}

fn events(outbox: &Receiver<String>) -> Vec<Event> {
    outbox
        .try_iter()
        .map(|line| Event::from_message(&parse_line(line.trim_end()).unwrap()).unwrap())
        .collect()
}

#[test]
fn the_first_scan_opens_every_supported_interface_and_updates_the_tray() {
    let world = World::with(&["a", "b"]);
    let (mut core, counts) = core(&world);
    core.rescan();
    assert_eq!(core.devices().len(), 2);
    assert_eq!(world.open.load(Ordering::SeqCst), 2);
    assert_eq!(*counts.lock().unwrap(), [2]);
}

#[test]
fn hello_and_interfaces_list_answer() {
    let world = World::with(&["a", "b"]);
    let (mut core, _) = core(&world);
    core.rescan();
    let outbox = connect(&mut core, 1);
    let hello = request(
        &mut core,
        1,
        &outbox,
        1,
        "hello",
        json!({"client": "t", "protocol": famulus_ipc::PROTOCOL}),
    )
    .unwrap();
    assert_eq!(hello["daemon"], json!("famulusd"));
    assert_eq!(hello["version"], json!(env!("CARGO_PKG_VERSION")));
    let list = request(&mut core, 1, &outbox, 2, "interfaces.list", Value::Null).unwrap();
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .all(|i| i["status"] == "unclaimed")
    );
    let ids: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["a", "b"]);
}

#[test]
fn interfaces_follow_rescans_without_device_events() {
    let world = World::with(&["a", "b"]);
    let (mut core, counts) = core(&world);
    core.rescan();
    let listener = connect(&mut core, 1);
    assert_eq!(
        request(&mut core, 1, &listener, 1, "events.subscribe", Value::Null).unwrap(),
        json!(true)
    );

    world.set(&["b", "c"]);
    core.rescan();

    // Protocol 1's events are about devices, and no driver claims these.
    assert!(events(&listener).is_empty());
    let list = request(&mut core, 1, &listener, 2, "interfaces.list", Value::Null).unwrap();
    let ids: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["b", "c"]);
    assert_eq!(world.open.load(Ordering::SeqCst), 2, "a closed, c opened");
    assert_eq!(
        *counts.lock().unwrap(),
        [2],
        "a swap keeps the count, so the tray isn't told again"
    );
}

#[test]
fn an_unchanged_rescan_says_nothing() {
    let world = World::with(&["a"]);
    let (mut core, counts) = core(&world);
    core.rescan();
    let listener = connect(&mut core, 1);
    request(&mut core, 1, &listener, 1, "events.subscribe", Value::Null).unwrap();
    core.rescan();
    assert!(events(&listener).is_empty());
    assert_eq!(
        *counts.lock().unwrap(),
        [1],
        "the tray is only told about changes"
    );
}

#[test]
fn protocol_errors_are_answered_and_the_connection_survives() {
    let world = World::with(&[]);
    let (mut core, _) = core(&world);
    let outbox = connect(&mut core, 1);

    send(&mut core, 1, "{oops");
    let Message::Response { id, result: Err(e) } =
        parse_line(outbox.try_recv().unwrap().trim_end()).unwrap()
    else {
        panic!("expected an error response");
    };
    assert_eq!((id, e.code), (Value::Null, codes::PARSE_ERROR));

    assert_eq!(
        request(&mut core, 1, &outbox, 5, "nope", Value::Null)
            .unwrap_err()
            .0,
        codes::METHOD_NOT_FOUND
    );
    let mismatch = request(
        &mut core,
        1,
        &outbox,
        6,
        "hello",
        json!({"client": "t", "protocol": 99}),
    );
    assert_eq!(mismatch.unwrap_err().0, codes::PROTOCOL_MISMATCH);

    // Notifications from clients need no answer.
    send(&mut core, 1, r#"{"jsonrpc":"2.0","method":"whatever"}"#);
    assert!(outbox.try_recv().is_err());
    assert!(request(&mut core, 1, &outbox, 7, "devices.list", Value::Null).is_ok());
    assert_eq!(
        request(
            &mut core,
            1,
            &outbox,
            8,
            "device.snapshot",
            json!({"device": "nope"})
        )
        .unwrap_err()
        .0,
        codes::UNKNOWN_DEVICE
    );
}

#[test]
fn disconnected_clients_are_forgotten() {
    let world = World::with(&["a"]);
    let (mut core, _) = core(&world);
    core.rescan();
    let outbox = connect(&mut core, 1);
    request(&mut core, 1, &outbox, 1, "events.subscribe", Value::Null).unwrap();
    assert!(core.handle(CoreEvent::Disconnected { client: 1 }));
    world.set(&[]);
    core.rescan();
    assert!(outbox.try_recv().is_err(), "the outbox was dropped");
}

#[test]
fn the_loop_coalesces_a_burst_of_hotplug_events_into_one_scan() {
    let world = World::with(&["a"]);
    let (core, _) = core(&world);
    let (tx, rx) = mpsc::channel();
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
    let world = World::with(&["a"]);
    let (core, _) = core(&world);
    let (tx, rx) = mpsc::channel();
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
