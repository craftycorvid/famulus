// SPDX-License-Identifier: GPL-3.0-or-later
//! The real daemon binary on a private endpoint, without a tray.

use famulus_ipc::{Client, Endpoint};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

fn private_endpoint() -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    let tag = format!(
        "famulusd-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    );
    if cfg!(windows) {
        format!(r"\\.\pipe\{tag}")
    } else {
        std::env::temp_dir()
            .join(format!("{tag}.sock"))
            .to_string_lossy()
            .into_owned()
    }
}

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(endpoint: &str) -> Daemon {
    let child = Command::new(env!("CARGO_BIN_EXE_famulusd"))
        .arg("--no-tray")
        .env("FAMULUS_SOCKET", endpoint)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start famulusd");
    Daemon(child)
}

fn connect(endpoint: &str) -> Client {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match Client::connect(&Endpoint::new(endpoint), "daemon-test") {
            Ok((client, hello)) => {
                assert_eq!(hello.daemon, "famulusd");
                return client;
            }
            Err(e) if Instant::now() > deadline => panic!("daemon never answered: {e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

#[test]
fn the_daemon_answers_list_and_subscribe() {
    let endpoint = private_endpoint();
    let _daemon = start(&endpoint);
    let mut client = connect(&endpoint);
    let interfaces = client.interfaces().unwrap();
    assert!(
        interfaces.iter().all(|i| i.interface.usage_page >= 0xff00),
        "{interfaces:?}"
    );
    client.devices().unwrap();
    client.subscribe().unwrap();
}

#[test]
fn a_second_daemon_on_the_same_endpoint_exits_with_already_running() {
    let endpoint = private_endpoint();
    let _daemon = start(&endpoint);
    drop(connect(&endpoint));
    let out = Command::new(env!("CARGO_BIN_EXE_famulusd"))
        .arg("--no-tray")
        .env("FAMULUS_SOCKET", &endpoint)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("already running"),
        "{out:?}"
    );
}
