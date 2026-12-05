// SPDX-License-Identifier: GPL-3.0-or-later
//! famulusctl against a real famulusd on a private endpoint.
//!
//! famulusd's binary is taken from next to famulusctl's: `cargo test --workspace`
//! (and so scripts/verify.sh and CI) builds both.

use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

fn famulusd() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_BIN_EXE_famulusctl"))
        .with_file_name(format!("famulusd{}", std::env::consts::EXE_SUFFIX));
    assert!(
        path.exists(),
        "{} is missing: run `cargo test --workspace`, which builds it",
        path.display()
    );
    path
}

fn private_endpoint() -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    let tag = format!(
        "famulusctl-test-{}-{}",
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

fn ctl(endpoint: &str, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_famulusctl"));
    command.args(args).env("FAMULUS_SOCKET", endpoint);
    command
}

/// Starts famulusd and waits until `famulusctl status` gets an answer.
fn start(endpoint: &str) -> (Daemon, Output) {
    let daemon = Command::new(famulusd())
        .arg("--no-tray")
        .env("FAMULUS_SOCKET", endpoint)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start famulusd");
    let daemon = Daemon(daemon);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let out = ctl(endpoint, &["status"]).output().unwrap();
        if out.status.success() || Instant::now() > deadline {
            return (daemon, out);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn status_shows_the_daemon() {
    let endpoint = private_endpoint();
    let (_daemon, out) = start(&endpoint);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let expected = concat!("famulusd ", env!("CARGO_PKG_VERSION"), " (protocol 0)");
    assert!(stdout.starts_with(expected), "{stdout:?}");
    assert!(stdout.contains(&endpoint), "names the endpoint: {stdout:?}");
}

#[test]
fn list_prints_a_table_or_says_there_is_nothing() {
    let endpoint = private_endpoint();
    let (_daemon, _) = start(&endpoint);
    let out = ctl(&endpoint, &["list"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    // CI machines have no Logitech or SteelSeries devices; a developer's machine may.
    assert!(
        stdout == "No supported devices.\n" || stdout.starts_with("ID "),
        "{stdout:?}"
    );
}

#[test]
fn watch_keeps_running_until_interrupted() {
    let endpoint = private_endpoint();
    let (_daemon, _) = start(&endpoint);
    let mut watch = ctl(&endpoint, &["watch"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let still_running = watch.try_wait().unwrap().is_none();
    let _ = watch.kill();
    let _ = watch.wait();
    assert!(still_running, "watch exited on its own");
}
