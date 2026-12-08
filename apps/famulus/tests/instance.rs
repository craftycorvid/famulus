// SPDX-License-Identifier: GPL-3.0-or-later
//! A second `famulus` asks the first to show itself and exits (spec
//! m2-ui-shell, criterion 12). The test holds the UI's endpoint itself, as
//! the first window would: the public `slint` crate has no headless backend
//! for the real binary, and CI has no display. The child gets no display
//! either, so one that tried to open a window would fail rather than show.

use famulus_ipc::{Connection, Endpoint, LineReader, parse_line};
use interprocess::local_socket::traits::Listener as _;
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

#[test]
fn a_second_famulus_asks_the_first_to_show_and_exits_at_once() {
    let tag = format!("famulus-instance-{}", std::process::id());
    let socket = if cfg!(windows) {
        format!(r"\\.\pipe\{tag}")
    } else {
        std::env::temp_dir()
            .join(format!("{tag}.sock"))
            .to_string_lossy()
            .into_owned()
    };
    let listener = famulus_ipc::listen(&Endpoint::new(&socket).for_ui()).unwrap();
    let (tx, lines) = channel();
    std::thread::spawn(move || {
        loop {
            let Ok(stream) = listener.accept() else {
                return;
            };
            let mut reader = LineReader::new(Connection::new(stream));
            while let Ok(Some(line)) = reader.next_line() {
                let _ = tx.send(line);
            }
        }
    });
    let home = std::env::temp_dir().join(format!("{tag}-home"));
    std::fs::create_dir_all(&home).unwrap();

    let started = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_famulus"))
        .env("FAMULUS_SOCKET", &socket)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("APPDATA", home.join("AppData"))
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start famulus");
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(1) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the second famulus was still running after 1 s");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let _ = std::fs::remove_dir_all(&home);
    let out = child.wait_with_output().unwrap();
    assert!(
        status.success(),
        "{status}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let line = lines
        .recv_timeout(Duration::from_secs(1))
        .expect("the second famulus asked to show the first");
    assert_eq!(parse_line(&line).unwrap().method(), Some("window.show"));
}
