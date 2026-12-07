// SPDX-License-Identifier: GPL-3.0-or-later
//! The session against a scripted fake daemon on a private endpoint.

use super::*;
use famulus_ipc::{Event, LineReader, Message, parse_line};
use famulus_model::{Battery, BatteryState, DeviceInfo, DeviceKind, DeviceStatus, SupportLevel};
use interprocess::local_socket::traits::Listener as _;
use serde_json::json;
use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};

fn private_endpoint() -> Endpoint {
    static N: AtomicU32 = AtomicU32::new(0);
    let tag = format!(
        "famulus-ui-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    );
    Endpoint::new(if cfg!(windows) {
        format!(r"\\.\pipe\{tag}")
    } else {
        std::env::temp_dir()
            .join(format!("{tag}.sock"))
            .to_string_lossy()
            .into_owned()
    })
}

fn device(id: &str) -> DeviceStatus {
    DeviceStatus {
        info: DeviceInfo {
            id: id.into(),
            name: "Aerox 9 Wireless".into(),
            kind: DeviceKind::Mouse,
            driver: "steelseries".into(),
            support: SupportLevel::Verified,
            via: None,
        },
        online: true,
        battery: None,
    }
}

fn battery() -> Battery {
    Battery {
        level: Some(40),
        state: BatteryState::Charging,
        voltage_mv: None,
    }
}

/// Answers hello, events.subscribe and devices.list for one client, then
/// sends every kind of event and hangs up.
fn fake_daemon(endpoint: &Endpoint) -> std::thread::JoinHandle<Vec<String>> {
    let listener = famulus_ipc::listen(endpoint).unwrap();
    std::thread::spawn(move || {
        let conn = famulus_ipc::Connection::new(listener.accept().unwrap());
        let mut out = conn.clone();
        let mut lines = LineReader::new(conn);
        let mut methods = Vec::new();
        while methods.len() < 3 {
            let Message::Request { id, method, .. } =
                parse_line(&lines.next_line().unwrap().unwrap()).unwrap()
            else {
                panic!("expected a request");
            };
            let result = match method.as_str() {
                "hello" => json!({"daemon": "famulusd", "version": "9.9.9", "protocol": 1}),
                "events.subscribe" => json!(true),
                "devices.list" => json!([device("a")]),
                other => panic!("unexpected {other}"),
            };
            out.write_all(
                Message::Response {
                    id,
                    result: Ok(result),
                }
                .to_line()
                .as_bytes(),
            )
            .unwrap();
            methods.push(method);
        }
        for event in [
            Event::DeviceAdded(device("b")),
            Event::DeviceOnline {
                device: "b".into(),
                online: false,
            },
            Event::BatteryChanged {
                device: "b".into(),
                battery: Some(battery()),
            },
            Event::SettingChanged {
                device: "b".into(),
                setting: "dpi".into(),
                value: json!(800),
            },
            Event::DeviceRemoved { device: "a".into() },
        ] {
            out.write_all(event.to_message().to_line().as_bytes())
                .unwrap();
        }
        methods
    })
}

#[test]
fn without_a_daemon_the_session_reports_it_isnt_running() {
    let mut updates = Vec::new();
    let (_requests, inbox) = channel();
    run(&private_endpoint(), inbox, &mut |u| updates.push(u));
    assert_eq!(
        updates,
        [Update::Disconnected("famulusd isn't running".into())]
    );
}

#[test]
fn a_session_subscribes_before_listing_and_follows_events_until_the_daemon_goes() {
    let endpoint = private_endpoint();
    let daemon = fake_daemon(&endpoint);
    let mut updates = Vec::new();
    let (_requests, inbox) = channel();
    run(&endpoint, inbox, &mut |u| updates.push(u));
    assert_eq!(
        daemon.join().unwrap(),
        ["hello", "events.subscribe", "devices.list"]
    );
    assert_eq!(
        updates,
        [
            Update::Connected {
                daemon: "famulusd".into(),
                version: "9.9.9".into()
            },
            Update::Devices(vec![device("a")]),
            Update::Added(device("b")),
            Update::Online {
                device: "b".into(),
                online: false
            },
            Update::Battery {
                device: "b".into(),
                battery: Some(battery())
            },
            Update::SettingChanged {
                device: "b".into(),
                setting: "dpi".into(),
                value: json!(800)
            },
            Update::Removed("a".into()),
            Update::Disconnected("famulusd stopped".into()),
        ]
    );
}

/// Answers hello, events.subscribe and devices.list, in that order.
fn greet(out: &mut famulus_ipc::Connection, lines: &mut LineReader<famulus_ipc::Connection>) {
    for expected in ["hello", "events.subscribe", "devices.list"] {
        let (id, method) = next_request(lines);
        assert_eq!(method, expected);
        let result = match expected {
            "hello" => json!({"daemon": "famulusd", "version": "9.9.9", "protocol": 1}),
            "events.subscribe" => json!(true),
            _ => json!([device("a")]),
        };
        answer(out, id, Ok(result));
    }
}

fn next_request(lines: &mut LineReader<famulus_ipc::Connection>) -> (serde_json::Value, String) {
    let line = lines.next_line().unwrap().expect("a request");
    let Message::Request { id, method, .. } = parse_line(&line).unwrap() else {
        panic!("expected a request: {line}");
    };
    (id, method)
}

fn answer(
    out: &mut famulus_ipc::Connection,
    id: serde_json::Value,
    result: Result<serde_json::Value, famulus_ipc::RpcError>,
) {
    out.write_all(Message::Response { id, result }.to_line().as_bytes())
        .unwrap();
}

/// A daemon that greets one client, then runs `script` on its connection.
fn scripted(
    endpoint: &Endpoint,
    script: impl FnOnce(&mut famulus_ipc::Connection, &mut LineReader<famulus_ipc::Connection>)
    + Send
    + 'static,
) -> std::thread::JoinHandle<()> {
    let listener = famulus_ipc::listen(endpoint).unwrap();
    std::thread::spawn(move || {
        let conn = famulus_ipc::Connection::new(listener.accept().unwrap());
        let mut out = conn.clone();
        let mut lines = LineReader::new(conn);
        greet(&mut out, &mut lines);
        script(&mut out, &mut lines);
    })
}

/// Runs a session on its own thread; its updates arrive on the receiver.
fn session(endpoint: Endpoint, inbox: Inbox) -> std::sync::mpsc::Receiver<Update> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || run(&endpoint, inbox, &mut |u| tx.send(u).unwrap()));
    rx
}

fn updates_until_disconnected(rx: &std::sync::mpsc::Receiver<Update>) -> Vec<Update> {
    let mut updates = Vec::new();
    loop {
        let update = rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the session's next update within 10 s");
        let done = matches!(update, Update::Disconnected(_));
        updates.push(update);
        if done {
            return updates;
        }
    }
}

fn snapshot(id: &str) -> famulus_model::Snapshot {
    famulus_model::Snapshot {
        status: device(id),
        details: vec![],
        settings: vec![],
        values: serde_json::Map::new(),
    }
}

#[test]
fn requests_go_out_without_waiting_and_replies_are_matched_by_id() {
    let endpoint = private_endpoint();
    let daemon = scripted(&endpoint, |out, lines| {
        // Both arrive before either is answered: the session didn't wait.
        let (snapshot_id, method) = next_request(lines);
        assert_eq!(method, "device.snapshot");
        let (write_id, method) = next_request(lines);
        assert_eq!(method, "setting.write");
        let offline = famulus_ipc::RpcError::new(famulus_ipc::codes::OFFLINE, "offline");
        answer(out, write_id, Err(offline));
        answer(out, snapshot_id, Ok(json!(snapshot("a"))));
    });
    let (requests, inbox) = channel();
    requests.send(Request::Snapshot { device: "a".into() });
    requests.send(Request::Write {
        device: "a".into(),
        setting: "dpi".into(),
        value: json!(800),
        seq: 7,
    });
    let updates = updates_until_disconnected(&session(endpoint, inbox));
    daemon.join().unwrap();
    assert_eq!(
        updates,
        [
            Update::Connected {
                daemon: "famulusd".into(),
                version: "9.9.9".into()
            },
            Update::Devices(vec![device("a")]),
            Update::WriteDone {
                device: "a".into(),
                setting: "dpi".into(),
                seq: 7,
                result: Err(ReqError::Rpc(famulus_ipc::RpcError::new(
                    famulus_ipc::codes::OFFLINE,
                    "offline"
                ))),
            },
            Update::Snapshot {
                device: "a".into(),
                result: Ok(snapshot("a")),
            },
            Update::Disconnected("famulusd stopped".into()),
        ]
    );
}

#[test]
fn a_lost_connection_fails_every_outstanding_request_then_disconnects() {
    let endpoint = private_endpoint();
    let daemon = scripted(&endpoint, |_, lines| {
        assert_eq!(next_request(lines).1, "setting.read");
        assert_eq!(next_request(lines).1, "setting.write");
        // Hang up with both unanswered.
    });
    let (requests, inbox) = channel();
    requests.send(Request::Read {
        device: "a".into(),
        setting: "dpi".into(),
    });
    requests.send(Request::Write {
        device: "a".into(),
        setting: "hires".into(),
        value: json!(true),
        seq: 1,
    });
    let updates = updates_until_disconnected(&session(endpoint, inbox));
    daemon.join().unwrap();
    assert_eq!(
        updates[2..],
        [
            Update::ReadDone {
                device: "a".into(),
                setting: "dpi".into(),
                result: Err(ReqError::Lost),
            },
            Update::WriteDone {
                device: "a".into(),
                setting: "hires".into(),
                seq: 1,
                result: Err(ReqError::Lost),
            },
            Update::Disconnected("famulusd stopped".into()),
        ]
    );
}
