// SPDX-License-Identifier: GPL-3.0-or-later
//! The window's session against a real `famulusd --demo` on a private
//! endpoint, with its own config directory and home, so no test reads or
//! writes anywhere else, and none talks to hardware.
//!
//! famulusd's and famulusctl's binaries are taken from next to famulus's:
//! `cargo test --workspace` (and so scripts/verify.sh and CI) builds all three.

use famulus::session::{Request, Update, channel, run};
use famulus_ipc::{Client, Endpoint};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(10);

fn sibling(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_BIN_EXE_famulus"))
        .with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    assert!(
        path.exists(),
        "{} is missing: run `cargo test --workspace`, which builds it",
        path.display()
    );
    path
}

fn unique(what: &str) -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "famulus-test-{what}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// `famulusd --demo` on a private endpoint with its own config directory;
/// both go when it's dropped.
struct Demo {
    child: Child,
    endpoint: String,
    config: PathBuf,
}

impl Drop for Demo {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.config);
    }
}

impl Demo {
    /// Starts the demo and waits until its three devices are online.
    fn start() -> Demo {
        let tag = unique("sock");
        let endpoint = if cfg!(windows) {
            format!(r"\\.\pipe\{tag}")
        } else {
            std::env::temp_dir()
                .join(format!("{tag}.sock"))
                .to_string_lossy()
                .into_owned()
        };
        let config = std::env::temp_dir().join(unique("config"));
        let home = config.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let child = Command::new(sibling("famulusd"))
            .args(["--no-tray", "--demo"])
            .env("FAMULUS_SOCKET", &endpoint)
            .env("FAMULUS_CONFIG_DIR", &config)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("APPDATA", home.join("AppData"))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start famulusd");
        let demo = Demo {
            child,
            endpoint,
            config,
        };
        let deadline = Instant::now() + PATIENCE;
        loop {
            let online = Client::connect(&demo.endpoint(), "famulus-test")
                .and_then(|(mut client, _)| client.devices())
                .map(|devices| devices.iter().filter(|d| d.online).count());
            if online.as_ref().is_ok_and(|n| *n == 3) {
                return demo;
            }
            assert!(Instant::now() < deadline, "demo devices: {online:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn endpoint(&self) -> Endpoint {
        Endpoint::new(&self.endpoint)
    }

    /// `famulusctl set`, on a connection of its own.
    fn set(&self, device: &str, setting: &str, value: &str) {
        let out = Command::new(sibling("famulusctl"))
            .args(["set", device, setting, value])
            .env("FAMULUS_SOCKET", &self.endpoint)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
}

fn next(updates: &Receiver<Update>) -> Update {
    updates
        .recv_timeout(PATIENCE)
        .expect("the session's next update")
}

/// The next update that `pick` wants, passing over the others (events from
/// the demo's devices coming online, for one).
fn wait_for<T>(updates: &Receiver<Update>, mut pick: impl FnMut(Update) -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        assert!(Instant::now() < deadline, "no such update");
        if let Some(found) = pick(next(updates)) {
            return found;
        }
    }
}

#[test]
fn the_session_lists_snapshots_writes_and_follows_the_demo() {
    let demo = Demo::start();
    let (requests, inbox) = channel();
    let (tx, updates) = std::sync::mpsc::channel();
    let endpoint = demo.endpoint();
    std::thread::spawn(move || run(&endpoint, inbox, &mut |u| tx.send(u).unwrap()));

    let devices = wait_for(&updates, |u| match u {
        Update::Devices(devices) => Some(devices),
        _ => None,
    });
    let ids: Vec<&str> = devices.iter().map(|d| d.info.id.as_str()).collect();
    assert_eq!(ids, ["demo:headset", "demo:mouse", "demo:rival"]);

    for id in &ids {
        requests.send(Request::Snapshot {
            device: id.to_string(),
        });
        let snapshot = wait_for(&updates, |u| match u {
            Update::Snapshot { device, result } if device == *id => Some(result),
            _ => None,
        })
        .expect("a snapshot");
        assert_eq!(snapshot.status.info.id, *id);
        assert!(!snapshot.settings.is_empty(), "{id} has settings");
    }

    let writes: [(&str, &str, Value); 3] = [
        ("demo:headset", "sidetone", json!(64)),
        ("demo:mouse", "hires", json!(false)),
        ("demo:rival", "polling_rate", json!(500)),
    ];
    for (seq, (id, setting, value)) in writes.into_iter().enumerate() {
        requests.send(Request::Write {
            device: id.into(),
            setting: setting.into(),
            value: value.clone(),
            seq: seq as u64,
        });
        let accepted = wait_for(&updates, |u| match u {
            Update::WriteDone {
                device,
                setting: s,
                result,
                ..
            } if device == id && s == setting => Some(result),
            _ => None,
        });
        assert_eq!(accepted, Ok(value), "{id} {setting}");
    }

    demo.set("demo:headset", "sidetone", "100");
    let changed = wait_for(&updates, |u| match u {
        Update::SettingChanged {
            device,
            setting,
            value,
        } if device == "demo:headset" && setting == "sidetone" && value == json!(100) => {
            Some(value)
        }
        _ => None,
    });
    assert_eq!(changed, json!(100));
}
