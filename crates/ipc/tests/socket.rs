// SPDX-License-Identifier: GPL-3.0-or-later
//! A real client and server over a local socket (Unix socket or named pipe).

use famulus_ipc::{
    Call, ClaimStatus, Client, ClientError, Connection, Endpoint, Event, HelloResult, Incoming,
    InterfaceStatus, LineReader, Message, PROTOCOL, RpcError, codes, connect, listen, negotiate,
    parse_line,
};
use famulus_model::{DeviceInfo, DeviceKind, DeviceStatus, HidInterface, Snapshot, SupportLevel};
use interprocess::local_socket::traits::Listener as _;
use serde_json::{Map, json};
use std::io::{ErrorKind, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

fn unique_endpoint() -> Endpoint {
    static N: AtomicU32 = AtomicU32::new(0);
    let tag = format!(
        "famulus-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    );
    if cfg!(windows) {
        Endpoint::new(format!(r"\\.\pipe\{tag}"))
    } else {
        Endpoint::new(std::env::temp_dir().join(format!("{tag}.sock")))
    }
}

fn iface() -> HidInterface {
    HidInterface {
        id: "1038:1858:3".into(),
        vendor_id: 0x1038,
        product_id: 0x1858,
        interface_number: 3,
        usage_page: 0xffc0,
        usage: 1,
        manufacturer: "SteelSeries".into(),
        product: "Aerox 9 Wireless".into(),
    }
}

fn status() -> DeviceStatus {
    DeviceStatus {
        info: DeviceInfo {
            id: "demo:mouse".into(),
            name: "Demo mouse".into(),
            kind: DeviceKind::Mouse,
            driver: "demo".into(),
            support: SupportLevel::Verified,
            via: None,
        },
        online: true,
        battery: None,
    }
}

fn snapshot() -> Snapshot {
    Snapshot {
        status: status(),
        details: vec![("Driver".into(), "demo".into())],
        settings: Vec::new(),
        values: Map::new(),
    }
}

fn interfaces() -> Vec<InterfaceStatus> {
    vec![InterfaceStatus {
        interface: iface(),
        status: ClaimStatus::Unclaimed,
        driver: None,
        error: None,
    }]
}

/// Answers every protocol 1 request like a minimal daemon, then sends one
/// event after the subscription. Writes to "locked" fail with -32013.
fn serve_one_client(listener: interprocess::local_socket::Listener) {
    let mut tx = Connection::new(listener.accept().unwrap());
    let mut lines = LineReader::new(tx.clone());
    while let Some(line) = lines.next_line().unwrap() {
        let Message::Request { id, method, params } = parse_line(&line).unwrap() else {
            panic!("expected a request: {line}");
        };
        let call = Call::parse(&method, params).unwrap();
        let result = match &call {
            Call::Hello(p) => {
                negotiate(p).unwrap();
                json!(HelloResult {
                    daemon: "test".into(),
                    version: "0".into(),
                    protocol: PROTOCOL
                })
            }
            Call::DevicesList => json!([status()]),
            Call::DeviceSnapshot(p) if p.device == "demo:mouse" => json!(snapshot()),
            Call::DeviceSnapshot(_) => json!(null),
            Call::SettingRead(p) => json!(format!("{}/{}", p.device, p.setting)),
            Call::SettingWrite(p) if p.setting == "locked" => {
                let err = RpcError::new(codes::LOCKED, "locked by onboard_profiles")
                    .with_data(json!({"locked_by": "onboard_profiles", "value": 1}));
                tx.write_all(
                    Message::Response {
                        id,
                        result: Err(err),
                    }
                    .to_line()
                    .as_bytes(),
                )
                .unwrap();
                continue;
            }
            Call::SettingWrite(p) => p.value.clone(),
            Call::DeviceProbe(p) => json!({"probed": p.device}),
            Call::InterfacesList => json!(interfaces()),
            Call::EventsSubscribe => json!(true),
        };
        tx.write_all(
            Message::Response {
                id,
                result: Ok(result),
            }
            .to_line()
            .as_bytes(),
        )
        .unwrap();
        if call == Call::EventsSubscribe {
            let event = Event::DeviceRemoved {
                device: "demo:mouse".into(),
            };
            tx.write_all(event.to_message().to_line().as_bytes())
                .unwrap();
        }
    }
}

#[test]
fn client_and_server_talk_over_a_local_socket() {
    let ep = unique_endpoint();
    let listener = listen(&ep).unwrap();
    let server = thread::spawn(move || serve_one_client(listener));

    let (mut client, hello) = Client::connect(&ep, "socket-test").unwrap();
    assert_eq!(hello.daemon, "test");
    assert_eq!(hello.protocol, PROTOCOL);
    assert_eq!(client.devices().unwrap(), vec![status()]);
    assert_eq!(client.snapshot("demo:mouse").unwrap(), snapshot());
    assert_eq!(
        client.read("demo:mouse", "report_rate").unwrap(),
        json!("demo:mouse/report_rate")
    );
    assert_eq!(
        client
            .write("demo:mouse", "report_rate", json!(500))
            .unwrap(),
        json!(500)
    );
    match client.write("demo:mouse", "locked", json!(1)) {
        Err(ClientError::Rpc(e)) => {
            assert_eq!(e.code, codes::LOCKED);
            assert_eq!(
                e.data,
                Some(json!({"locked_by": "onboard_profiles", "value": 1}))
            );
        }
        other => panic!("expected the lock error, got {other:?}"),
    }
    assert_eq!(
        client.probe("demo:mouse").unwrap(),
        json!({"probed": "demo:mouse"})
    );
    assert_eq!(client.interfaces().unwrap(), interfaces());
    client.subscribe().unwrap();
    assert_eq!(
        client.next_event().unwrap(),
        Event::DeviceRemoved {
            device: "demo:mouse".into()
        }
    );

    drop(client);
    server.join().unwrap();
}

#[test]
fn a_second_listener_on_a_live_endpoint_is_refused() {
    let ep = unique_endpoint();
    let first = listen(&ep).unwrap();
    // The single-instance probe needs no accept: a Unix socket queues it in the
    // backlog, and a named pipe instance takes a client while it listens. Don't
    // accept it either: on Windows, a client that has already gone when accept
    // starts is dropped, and accept waits for the next client, which never comes.
    let err = listen(&ep).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::AddrInUse, "{err}");
    drop(first);
}

#[cfg(unix)]
#[test]
fn a_stale_socket_file_is_replaced() {
    let ep = unique_endpoint();
    drop(std::os::unix::net::UnixListener::bind(ep.path()).unwrap()); // leaves the file behind
    assert!(ep.path().exists());
    let listener = listen(&ep).unwrap();
    let server = thread::spawn(move || serve_one_client(listener));
    let (client, _) = Client::connect(&ep, "stale-test").unwrap();
    drop(client);
    server.join().unwrap();
}

#[test]
fn connecting_with_no_daemon_fails_cleanly() {
    assert!(connect(&unique_endpoint()).is_err());
}

/// Reads one request and returns its id and call.
fn next_request(lines: &mut LineReader<Connection>) -> (serde_json::Value, Call) {
    let line = lines.next_line().unwrap().expect("a request");
    let Message::Request { id, method, params } = parse_line(&line).unwrap() else {
        panic!("expected a request: {line}");
    };
    (id, Call::parse(&method, params).unwrap())
}

fn reply(tx: &mut Connection, id: serde_json::Value, result: Result<serde_json::Value, RpcError>) {
    tx.write_all(Message::Response { id, result }.to_line().as_bytes())
        .unwrap();
}

fn answer_hello(tx: &mut Connection, lines: &mut LineReader<Connection>) {
    let (id, call) = next_request(lines);
    assert!(matches!(call, Call::Hello(_)), "{call:?}");
    let hello = HelloResult {
        daemon: "test".into(),
        version: "0".into(),
        protocol: PROTOCOL,
    };
    reply(tx, id, Ok(json!(hello)));
}

#[test]
fn a_split_client_sends_without_waiting_and_matches_replies_by_id() {
    let ep = unique_endpoint();
    let listener = listen(&ep).unwrap();
    let server = thread::spawn(move || {
        let mut tx = Connection::new(listener.accept().unwrap());
        let mut lines = LineReader::new(tx.clone());
        answer_hello(&mut tx, &mut lines);
        // Both requests arrive before either is answered: the client didn't wait.
        let (first, _) = next_request(&mut lines);
        let (second, call) = next_request(&mut lines);
        assert!(matches!(call, Call::SettingWrite(_)), "{call:?}");
        let err = RpcError::new(codes::OFFLINE, "offline");
        reply(&mut tx, second, Err(err));
        let event = Event::DeviceOnline {
            device: "demo:mouse".into(),
            online: true,
        };
        tx.write_all(event.to_message().to_line().as_bytes())
            .unwrap();
        reply(&mut tx, first, Ok(json!(snapshot())));
        // Hold the connection until the client has read everything.
        assert_eq!(lines.next_line().unwrap(), None);
    });

    let (client, _) = Client::connect(&ep, "split-test").unwrap();
    let (mut requests, mut inbound) = client.split();
    let snapshot_id = requests
        .send(&Call::DeviceSnapshot(famulus_ipc::DeviceParams {
            device: "demo:mouse".into(),
        }))
        .unwrap();
    let write_id = requests
        .send(&Call::SettingWrite(famulus_ipc::WriteParams {
            device: "demo:mouse".into(),
            setting: "report_rate".into(),
            value: json!(500),
        }))
        .unwrap();
    assert_ne!(snapshot_id, write_id);

    match inbound.receive().unwrap() {
        Incoming::Reply { id, result: Err(e) } => {
            assert_eq!(id, write_id);
            assert_eq!(e.code, codes::OFFLINE);
        }
        other => panic!("expected the write's error first, got {other:?}"),
    }
    assert_eq!(
        inbound.receive().unwrap(),
        Incoming::Event(Event::DeviceOnline {
            device: "demo:mouse".into(),
            online: true
        })
    );
    assert_eq!(
        inbound.receive().unwrap(),
        Incoming::Reply {
            id: snapshot_id,
            result: Ok(json!(snapshot()))
        }
    );
    drop(requests);
    drop(inbound);
    server.join().unwrap();
}

#[test]
fn events_that_arrived_before_the_split_come_first() {
    let ep = unique_endpoint();
    let listener = listen(&ep).unwrap();
    let server = thread::spawn(move || {
        let mut tx = Connection::new(listener.accept().unwrap());
        let mut lines = LineReader::new(tx.clone());
        answer_hello(&mut tx, &mut lines);
        let (id, call) = next_request(&mut lines);
        assert_eq!(call, Call::EventsSubscribe);
        // An event overtakes the subscription's own reply.
        let event = Event::DeviceRemoved {
            device: "demo:mouse".into(),
        };
        tx.write_all(event.to_message().to_line().as_bytes())
            .unwrap();
        reply(&mut tx, id, Ok(json!(true)));
        assert_eq!(lines.next_line().unwrap(), None);
    });

    let (mut client, _) = Client::connect(&ep, "split-test").unwrap();
    client.subscribe().unwrap();
    let (requests, mut inbound) = client.split();
    assert_eq!(
        inbound.receive().unwrap(),
        Incoming::Event(Event::DeviceRemoved {
            device: "demo:mouse".into()
        })
    );
    drop(requests);
    drop(inbound);
    server.join().unwrap();
}

#[test]
fn a_closed_connection_ends_the_inbound_stream_with_an_error() {
    let ep = unique_endpoint();
    let listener = listen(&ep).unwrap();
    let server = thread::spawn(move || {
        let mut tx = Connection::new(listener.accept().unwrap());
        let mut lines = LineReader::new(tx.clone());
        answer_hello(&mut tx, &mut lines);
    });
    let (client, _) = Client::connect(&ep, "split-test").unwrap();
    let (_requests, mut inbound) = client.split();
    server.join().unwrap();
    match inbound.receive() {
        Err(ClientError::Io(e)) => assert_eq!(e.kind(), ErrorKind::UnexpectedEof, "{e}"),
        other => panic!("expected the end of the stream, got {other:?}"),
    }
}
