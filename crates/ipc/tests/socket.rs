// SPDX-License-Identifier: GPL-3.0-or-later
//! A real client and server over a local socket (Unix socket or named pipe).

use famulus_ipc::{
    Call, Client, Connection, Endpoint, Event, HelloResult, LineReader, Message, PROTOCOL, connect,
    listen, negotiate, parse_line,
};
use famulus_model::HidInterface;
use interprocess::local_socket::traits::Listener as _;
use serde_json::json;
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

/// Answers hello / devices.list / events.subscribe like a minimal daemon,
/// then sends one event after the subscription.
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
            Call::DevicesList => json!([iface()]),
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
            let event = Event::DeviceRemoved { id: iface().id };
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
    assert_eq!(client.devices().unwrap(), vec![iface()]);
    client.subscribe().unwrap();
    assert_eq!(
        client.next_event().unwrap(),
        Event::DeviceRemoved { id: iface().id }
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
