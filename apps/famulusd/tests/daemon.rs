// SPDX-License-Identifier: GPL-3.0-or-later
//! The real daemon binary on a private endpoint, without a tray. Every run
//! gets temporary config and home directories, so nothing is written
//! anywhere else. Tests never talk to hardware: a real-mode daemon runs only
//! where no driver claims anything plugged in.

use famulus_ipc::{Client, Endpoint};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(10);

fn unique(what: &str) -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "famulusd-test-{what}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

fn private_endpoint() -> String {
    let tag = unique("sock");
    if cfg!(windows) {
        format!(r"\\.\pipe\{tag}")
    } else {
        std::env::temp_dir()
            .join(format!("{tag}.sock"))
            .to_string_lossy()
            .into_owned()
    }
}

/// A fresh directory under the system's temporary directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(what: &str) -> TempDir {
        let dir = std::env::temp_dir().join(unique(what));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn is_empty(&self) -> bool {
        std::fs::read_dir(&self.0).unwrap().next().is_none()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts famulusd with `args`. `config` is FAMULUS_CONFIG_DIR, or none at
/// all; every place the OS keeps settings points into `home`.
fn start(endpoint: &str, args: &[&str], config: Option<&Path>, home: &Path) -> Daemon {
    let mut command = Command::new(env!("CARGO_BIN_EXE_famulusd"));
    command
        .arg("--no-tray")
        .args(args)
        .env("FAMULUS_SOCKET", endpoint)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("APPDATA", home.join("AppData"))
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match config {
        Some(dir) => command.env("FAMULUS_CONFIG_DIR", dir),
        None => command.env_remove("FAMULUS_CONFIG_DIR"),
    };
    Daemon(command.spawn().expect("start famulusd"))
}

/// An interface plugged in here that a real driver claims, if any. A
/// real-mode daemon would open it and send it requests (a SteelSeries
/// mouse's battery read, for one). Enumerating sends nothing.
fn claimed_hardware() -> Option<String> {
    let found = famulus_hid::Enumerator::new().ok()?.scan().ok()?;
    let drivers = famulus_drivers::all();
    found
        .into_iter()
        .find(|f| drivers.iter().any(|d| d.claims(&f.info)))
        .map(|f| f.info.id)
}

fn connect(endpoint: &str) -> Client {
    let deadline = Instant::now() + PATIENCE;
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

/// Waits until the demo's three devices are online.
fn demo_online(client: &mut Client) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let devices = client.devices().unwrap();
        if devices.len() == 3 && devices.iter().all(|d| d.online) {
            return;
        }
        assert!(Instant::now() < deadline, "demo devices: {devices:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_daemon_answers_list_and_subscribe() {
    if let Some(id) = claimed_hardware() {
        eprintln!("skipped: {id} is plugged in, and a real-mode daemon would talk to it");
        return;
    }
    let (config, home) = (TempDir::new("config"), TempDir::new("home"));
    let endpoint = private_endpoint();
    let _daemon = start(&endpoint, &[], Some(&config.0), &home.0);
    let mut client = connect(&endpoint);
    let interfaces = client.interfaces().unwrap();
    assert!(
        interfaces.iter().all(|i| i.interface.usage_page >= 0xff00),
        "{interfaces:?}"
    );
    // Nothing plugged in here that a driver claims.
    assert_eq!(client.devices().unwrap(), []);
    client.subscribe().unwrap();
}

#[test]
fn a_second_daemon_on_the_same_endpoint_exits_with_already_running() {
    let (config, home) = (TempDir::new("config"), TempDir::new("home"));
    let endpoint = private_endpoint();
    let _daemon = start(&endpoint, &["--demo"], Some(&config.0), &home.0);
    drop(connect(&endpoint));
    // Real mode, which stops at the endpoint, before looking for hardware.
    let out = Command::new(env!("CARGO_BIN_EXE_famulusd"))
        .arg("--no-tray")
        .env("FAMULUS_SOCKET", &endpoint)
        .env("FAMULUS_CONFIG_DIR", &config.0)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("already running"),
        "{out:?}"
    );
}

#[test]
fn the_demo_devices_come_online() {
    let (config, home) = (TempDir::new("config"), TempDir::new("home"));
    let endpoint = private_endpoint();
    let _daemon = start(&endpoint, &["--demo"], Some(&config.0), &home.0);
    let mut client = connect(&endpoint);
    demo_online(&mut client);
    let mut ids: Vec<String> = client
        .devices()
        .unwrap()
        .into_iter()
        .map(|d| d.info.id)
        .collect();
    ids.sort();
    assert_eq!(ids, ["demo:headset", "demo:mouse", "demo:rival"]);
    let interfaces = client.interfaces().unwrap();
    assert_eq!(interfaces.len(), 3);
    assert!(
        interfaces
            .iter()
            .all(|i| i.driver.as_deref() == Some("demo"))
    );
}

#[test]
fn demo_values_survive_a_restart() {
    let (config, home) = (TempDir::new("config"), TempDir::new("home"));
    let endpoint = private_endpoint();
    let daemon = start(&endpoint, &["--demo"], Some(&config.0), &home.0);
    let mut client = connect(&endpoint);
    demo_online(&mut client);
    // A host value, and a write-only one.
    client
        .write("demo:mouse", "report_rate", json!(500))
        .unwrap();
    client
        .write("demo:rival", "sensitivity", json!([400, 800]))
        .unwrap();

    let file = config.0.join("devices.json");
    let deadline = Instant::now() + PATIENCE;
    loop {
        let stored: Option<Value> = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        if let Some(stored) = stored
            && stored["devices"]["demo:mouse"]["values"]["report_rate"] == json!(500)
            && stored["devices"]["demo:rival"]["values"]["sensitivity"] == json!([400, 800])
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "devices.json never got both values"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(client);
    drop(daemon);

    let _daemon = start(&endpoint, &["--demo"], Some(&config.0), &home.0);
    let mut client = connect(&endpoint);
    demo_online(&mut client);
    let mouse = client.snapshot("demo:mouse").unwrap();
    assert_eq!(mouse.values["report_rate"], json!(500), "re-applied");
    assert_eq!(
        client.read("demo:mouse", "report_rate").unwrap(),
        json!(500),
        "on the device itself"
    );
    let rival = client.snapshot("demo:rival").unwrap();
    assert_eq!(
        rival.values["sensitivity"],
        json!([400, 800]),
        "last written"
    );
    assert!(
        home.is_empty(),
        "nothing written outside the config directory"
    );
}

#[test]
fn the_demo_without_a_config_dir_writes_nothing() {
    let home = TempDir::new("home");
    let endpoint = private_endpoint();
    let _daemon = start(&endpoint, &["--demo"], None, &home.0);
    let mut client = connect(&endpoint);
    demo_online(&mut client);
    client
        .write("demo:mouse", "report_rate", json!(500))
        .unwrap();
    // Longer than the store waits before writing.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(home.is_empty(), "the demo left something behind");
}
