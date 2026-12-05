// SPDX-License-Identifier: GPL-3.0-or-later
//! famulusctl against a real famulusd on a private endpoint, mostly with
//! `--demo`. Every daemon gets a temporary config directory and home, so no
//! test reads or writes anywhere else (rivalcfg's settings included). Tests
//! never talk to hardware: a real-mode daemon runs only where no driver
//! claims anything plugged in.
//!
//! famulusd's binary is taken from next to famulusctl's: `cargo test --workspace`
//! (and so scripts/verify.sh and CI) builds both.

use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(10);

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

fn unique(what: &str) -> String {
    static N: AtomicU32 = AtomicU32::new(0);
    format!(
        "famulusctl-test-{what}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// A daemon on a private endpoint with its own config directory; both go
/// when it's dropped.
struct Daemon {
    child: Child,
    endpoint: String,
    config: PathBuf,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.config);
    }
}

impl Daemon {
    /// Starts famulusd and waits until `famulusctl status` gets an answer.
    fn start(args: &[&str]) -> Daemon {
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
        let child = Command::new(famulusd())
            .arg("--no-tray")
            .args(args)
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
        let daemon = Daemon {
            child,
            endpoint,
            config,
        };
        let deadline = Instant::now() + PATIENCE;
        while !daemon.run(&["status"]).status.success() {
            assert!(Instant::now() < deadline, "famulusd never answered");
            std::thread::sleep(Duration::from_millis(50));
        }
        daemon
    }

    /// `famulusd --demo`, once its three devices are online.
    fn demo() -> Daemon {
        let daemon = Daemon::start(&["--demo"]);
        let deadline = Instant::now() + PATIENCE;
        loop {
            let list = daemon.stdout(&["list"]);
            if list.lines().filter(|l| l.contains("online")).count() == 3 {
                return daemon;
            }
            assert!(Instant::now() < deadline, "demo devices: {list}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn ctl(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_famulusctl"));
        command.args(args).env("FAMULUS_SOCKET", &self.endpoint);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.ctl(args).output().unwrap()
    }

    /// stdout of a command that must succeed.
    fn stdout(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    /// A command that must fail with `code`; its stderr.
    fn fails(&self, args: &[&str], code: i32) -> String {
        let out = self.run(args);
        assert_eq!(out.status.code(), Some(code), "{args:?}: {out:?}");
        String::from_utf8(out.stderr).unwrap()
    }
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

// Either mode

#[test]
fn status_shows_the_daemon() {
    let daemon = Daemon::start(&["--demo"]);
    let stdout = daemon.stdout(&["status"]);
    let expected = concat!("famulusd ", env!("CARGO_PKG_VERSION"), " (protocol 1)");
    assert!(stdout.starts_with(expected), "{stdout:?}");
    assert!(
        stdout.contains(&daemon.endpoint),
        "names the endpoint: {stdout:?}"
    );
}

#[test]
fn watch_keeps_running_until_interrupted() {
    let daemon = Daemon::start(&["--demo"]);
    let mut watch = daemon
        .ctl(&["watch"])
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

// Real mode

#[test]
fn with_nothing_claimed_plugged_in_there_are_no_devices() {
    if let Some(id) = claimed_hardware() {
        eprintln!("skipped: {id} is plugged in, and a real-mode daemon would talk to it");
        return;
    }
    let daemon = Daemon::start(&[]);
    assert_eq!(daemon.stdout(&["list"]), "No devices.\n");
}

// The demo

#[test]
fn list_shows_the_demo_devices() {
    let daemon = Daemon::demo();
    let list = daemon.stdout(&["list"]);
    for id in ["demo:headset", "demo:mouse", "demo:rival"] {
        assert!(list.contains(id), "{id} in {list}");
    }
    assert!(list.contains("73%"), "the mouse's battery: {list}");
}

#[test]
fn show_prints_a_devices_settings_by_group() {
    let daemon = Daemon::demo();
    let shown = daemon.stdout(&["show", "superlight"]);
    assert!(shown.starts_with("PRO X SUPERLIGHT (demo)"), "{shown}");
    for text in ["Performance", "report_rate", "1000 Hz", "Onboard profiles"] {
        assert!(shown.contains(text), "{text} in {shown}");
    }
    let rival = daemon.stdout(&["show", "rival"]);
    assert!(rival.contains("write-only: last written"), "{rival}");
}

#[test]
fn get_reads_a_value_in_the_form_set_takes() {
    let daemon = Daemon::demo();
    assert_eq!(
        daemon.stdout(&["get", "superlight", "report_rate"]),
        "1000 Hz\n"
    );
    assert_eq!(daemon.stdout(&["get", "arctis", "sidetone"]), "40\n");
}

#[test]
fn set_works_for_every_kind_in_the_demo() {
    let daemon = Daemon::demo();
    let flat = |changes: &[(usize, i64)]| {
        (0..10)
            .map(|band| {
                let gain = changes.iter().find(|(b, _)| *b == band).map_or(0, |c| c.1);
                format!("{band}={gain}")
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    let eq = flat(&[(0, 3), (9, -2)]);
    let cases: &[(&str, &str, &[&str], &str)] = &[
        ("superlight", "hires", &["off"], "off"),
        ("superlight", "report_rate", &["500"], "500 Hz"),
        ("superlight", "report_rate", &["250 hz"], "250 Hz"),
        ("superlight", "dpi_extended", &["X=1600"], "X=1600,Y=800"),
        (
            "superlight",
            "dpi_extended",
            &["--json", r#"[["X", 400], ["Y", 400]]"#],
            "X=400,Y=400",
        ),
        ("arctis", "sidetone", &["64"], "64"),
        ("arctis", "equalizer", &["0=3,9=-2"], &eq),
        ("arctis", "auto_off", &["45"], "45"),
        ("rival", "sensitivity", &["400,800"], "400,800"),
        ("rival", "polling_rate", &["500"], "500 Hz"),
        ("rival", "color", &["#FF0000"], "#ff0000"),
        ("rival", "reactive", &["off"], "off"),
        // Last: it locks the mouse's DPI and report rate.
        (
            "superlight",
            "onboard_profiles",
            &["Profile 1"],
            "Profile 1",
        ),
    ];
    for (device, setting, value, expected) in cases {
        let args: Vec<&str> = ["set", device, setting]
            .iter()
            .chain(*value)
            .copied()
            .collect();
        daemon.stdout(&args);
        assert_eq!(
            daemon.stdout(&["get", device, setting]).trim_end(),
            *expected,
            "{args:?}"
        );
    }
    // An action has no value to read back.
    daemon.stdout(&["set", "rival", "rainbow"]);
}

#[test]
fn an_invalid_value_is_refused_before_it_is_sent() {
    let daemon = Daemon::demo();
    let why = daemon.fails(&["set", "arctis", "sidetone", "500"], 2);
    assert!(why.contains("128"), "says what it accepts: {why}");
    daemon.fails(&["set", "rival", "rainbow", "now"], 2);
    assert_eq!(daemon.stdout(&["get", "arctis", "sidetone"]), "40\n");
}

#[test]
fn a_locked_setting_exits_1_with_the_reason() {
    let daemon = Daemon::demo();
    daemon.stdout(&["set", "superlight", "onboard_profiles", "1"]);
    let why = daemon.fails(&["set", "superlight", "report_rate", "250"], 1);
    assert!(
        why.contains("Report rate is locked while Onboard profiles is Profile 1"),
        "{why}"
    );
}

#[test]
fn watch_prints_setting_changes() {
    let daemon = Daemon::demo();
    let mut watch = daemon
        .ctl(&["watch"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // It says it's watching once it has subscribed.
    let mut stderr = BufReader::new(watch.stderr.take().unwrap());
    let mut first = String::new();
    stderr.read_line(&mut first).unwrap();
    assert!(first.starts_with("Watching"), "{first}");
    let (tx, lines) = mpsc::channel();
    let stdout = BufReader::new(watch.stdout.take().unwrap());
    std::thread::spawn(move || {
        for line in stdout.lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    daemon.stdout(&["set", "superlight", "report_rate", "500"]);
    let deadline = Instant::now() + PATIENCE;
    let seen = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let line = lines.recv_timeout(left).expect("watch printed the change");
        if line.contains("report_rate") {
            break line;
        }
    };
    let _ = watch.kill();
    let _ = watch.wait();
    assert!(seen.starts_with("setting"), "{seen}");
    assert!(
        seen.contains("demo:mouse") && seen.contains("500"),
        "{seen}"
    );
}

#[test]
fn probe_prints_json_for_everything_or_one_device() {
    let daemon = Daemon::demo();
    let all: Value = serde_json::from_str(&daemon.stdout(&["probe"])).expect("JSON");
    assert_eq!(all["interfaces"].as_array().map(Vec::len), Some(3), "{all}");
    for (id, key) in [
        ("demo:headset", "headset"),
        ("demo:mouse", "mouse"),
        ("demo:rival", "rival"),
    ] {
        assert_eq!(all["devices"][id]["device"], key, "{all}");
    }
    let one: Value = serde_json::from_str(&daemon.stdout(&["probe", "rival"])).expect("JSON");
    assert_eq!(one["device"], "rival");
}

#[test]
fn an_ambiguous_device_lists_the_candidates_and_exits_2() {
    let daemon = Daemon::demo();
    let why = daemon.fails(&["show", "demo"], 2);
    for id in ["demo:headset", "demo:mouse", "demo:rival"] {
        assert!(why.contains(id), "{id} in {why}");
    }
}

#[test]
fn an_unknown_device_or_setting_exits_1() {
    let daemon = Daemon::demo();
    daemon.fails(&["show", "keyboard"], 1);
    let why = daemon.fails(&["get", "superlight", "nope"], 1);
    assert!(why.contains("report_rate"), "lists the settings: {why}");
}

#[test]
fn output_into_a_closed_pipe_stops_quietly() {
    let daemon = Daemon::demo();
    let mut probe = daemon
        .ctl(&["probe"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Like `famulusctl probe | head -1`, but nothing is read at all.
    drop(probe.stdout.take());
    let out = probe.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("panicked"), "{stderr}");
}
