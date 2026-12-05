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
            // Settings aren't shown yet (M2's device pages), so this is skipped.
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
            Update::Removed("a".into()),
            Update::Disconnected("famulusd stopped".into()),
        ]
    );
}
