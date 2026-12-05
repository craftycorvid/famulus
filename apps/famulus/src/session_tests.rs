// SPDX-License-Identifier: GPL-3.0-or-later
//! The session against a scripted fake daemon on a private endpoint.

use super::*;
use famulus_ipc::{Event, LineReader, Message, parse_line};
use famulus_model::HidInterface;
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

fn iface(id: &str) -> HidInterface {
    HidInterface {
        id: id.into(),
        vendor_id: 0x1038,
        product_id: 0x1858,
        interface_number: 3,
        usage_page: 0xffc0,
        usage: 1,
        manufacturer: "SteelSeries".into(),
        product: "Aerox 9 Wireless".into(),
    }
}

/// Answers hello, events.subscribe and devices.list for one client, then
/// sends one added and one removed event and hangs up.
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
                "hello" => json!({"daemon": "famulusd", "version": "9.9.9", "protocol": 0}),
                "events.subscribe" => json!(true),
                "devices.list" => json!([iface("a")]),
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
            Event::DeviceAdded(iface("b")),
            Event::DeviceRemoved { id: "a".into() },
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
    run(&private_endpoint(), &mut |u| updates.push(u));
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
    run(&endpoint, &mut |u| updates.push(u));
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
            Update::Devices(vec![iface("a")]),
            Update::Added(iface("b")),
            Update::Removed("a".into()),
            Update::Disconnected("famulusd stopped".into()),
        ]
    );
}
