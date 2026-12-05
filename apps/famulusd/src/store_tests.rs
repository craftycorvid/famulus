// SPDX-License-Identifier: GPL-3.0-or-later
//! The state store, in temporary directories only.

use super::*;
use serde_json::json;
use std::ffi::OsString;
use std::sync::atomic::{AtomicU32, Ordering};

/// A fresh directory under the system's temporary directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> TempDir {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "famulusd-store-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join(FILE)
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn read(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(self.file()).unwrap()).unwrap()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
    let vars: Vec<(String, OsString)> = vars
        .iter()
        .map(|(k, v)| (k.to_string(), OsString::from(v)))
        .collect();
    move |name| vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
}

// Where it lives

#[test]
fn famulus_config_dir_overrides_every_os() {
    let vars = env(&[
        ("FAMULUS_CONFIG_DIR", "/tmp/famulus-x"),
        ("HOME", "/home/a"),
        ("APPDATA", r"C:\Users\a\AppData\Roaming"),
    ]);
    for os in [Os::Linux, Os::Mac, Os::Windows] {
        assert_eq!(config_dir(os, &vars), Some(PathBuf::from("/tmp/famulus-x")));
    }
}

#[test]
fn linux_uses_xdg_config_home_then_dot_config() {
    let xdg = env(&[("XDG_CONFIG_HOME", "/home/a/.cfg"), ("HOME", "/home/a")]);
    assert_eq!(
        config_dir(Os::Linux, &xdg),
        Some(PathBuf::from("/home/a/.cfg/famulus"))
    );
    let home = env(&[("HOME", "/home/a")]);
    assert_eq!(
        config_dir(Os::Linux, &home),
        Some(PathBuf::from("/home/a/.config/famulus"))
    );
    // The XDG spec ignores an empty or relative XDG_CONFIG_HOME.
    let relative = env(&[("XDG_CONFIG_HOME", "cfg"), ("HOME", "/home/a")]);
    assert_eq!(
        config_dir(Os::Linux, &relative),
        Some(PathBuf::from("/home/a/.config/famulus"))
    );
    assert_eq!(config_dir(Os::Linux, &env(&[])), None);
}

#[test]
fn macos_uses_application_support_under_the_bundle_id() {
    let home = env(&[("HOME", "/Users/a")]);
    assert_eq!(
        config_dir(Os::Mac, &home),
        Some(PathBuf::from(
            "/Users/a/Library/Application Support/boo.corvid.famulus"
        ))
    );
    assert_eq!(config_dir(Os::Mac, &env(&[])), None);
}

#[test]
fn windows_uses_appdata() {
    let appdata = env(&[("APPDATA", r"C:\Users\a\AppData\Roaming")]);
    assert_eq!(
        config_dir(Os::Windows, &appdata),
        Some(PathBuf::from(r"C:\Users\a\AppData\Roaming").join("famulus"))
    );
    assert_eq!(config_dir(Os::Windows, &env(&[("HOME", "/x")])), None);
}

// Reading

#[test]
fn a_missing_file_is_an_empty_store_and_nothing_is_written() {
    let dir = TempDir::new();
    let mut store = Store::open(&dir.0);
    assert!(store.values("demo:mouse").is_empty());
    assert_eq!(store.deadline(), None);
    store.flush().unwrap();
    assert!(dir.names().is_empty(), "{:?}", dir.names());
}

#[test]
fn stored_values_are_read_back() {
    let dir = TempDir::new();
    std::fs::write(
        dir.file(),
        r#"{"version":1,"devices":{"demo:mouse":{"name":"Demo mouse","values":{"report_rate":500}}}}"#,
    )
    .unwrap();
    let store = Store::open(&dir.0);
    assert_eq!(
        Value::Object(store.values("demo:mouse")),
        json!({"report_rate": 500})
    );
    assert!(store.values("demo:headset").is_empty());
}

#[test]
fn an_unparseable_file_is_renamed_and_the_store_starts_empty() {
    for bad in ["{not json", r#"{"version":2,"devices":{}}"#, r#"[1,2,3]"#] {
        let dir = TempDir::new();
        std::fs::write(dir.file(), bad).unwrap();
        let store = Store::open(&dir.0);
        assert!(store.values("demo:mouse").is_empty());
        let names = dir.names();
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(names[0].starts_with("devices.json.bad-"), "{names:?}");
        let stamp = &names[0]["devices.json.bad-".len()..];
        assert!(stamp.parse::<u64>().is_ok(), "a unix time: {stamp}");
        assert_eq!(
            std::fs::read_to_string(dir.0.join(&names[0])).unwrap(),
            bad,
            "kept as it was"
        );
    }
}

// Writing

#[test]
fn several_changes_within_a_second_give_one_write() {
    let dir = TempDir::new();
    let mut store = Store::open(&dir.0);
    let t0 = Instant::now();
    store.set("demo:mouse", "Demo mouse", "report_rate", json!(500), t0);
    assert_eq!(store.deadline(), Some(t0 + QUIET));
    let t1 = t0 + Duration::from_millis(400);
    store.set("demo:mouse", "Demo mouse", "report_rate", json!(250), t1);
    store.set(
        "demo:rival",
        "Demo Rival",
        "sensitivity",
        json!([400, 800]),
        t1,
    );
    assert_eq!(
        store.deadline(),
        Some(t1 + QUIET),
        "each change restarts the wait"
    );
    assert!(!dir.file().exists(), "nothing written before the deadline");

    store.flush().unwrap();
    assert_eq!(store.deadline(), None);
    assert_eq!(
        dir.read(),
        json!({"version": 1, "devices": {
            "demo:mouse": {"name": "Demo mouse", "values": {"report_rate": 250}},
            "demo:rival": {"name": "Demo Rival", "values": {"sensitivity": [400, 800]}},
        }})
    );
    let modified = std::fs::metadata(dir.file()).unwrap().modified().unwrap();
    store.flush().unwrap();
    assert_eq!(
        std::fs::metadata(dir.file()).unwrap().modified().unwrap(),
        modified,
        "nothing new: no second write"
    );
}

#[test]
fn setting_the_stored_value_again_is_no_change() {
    let dir = TempDir::new();
    let mut store = Store::open(&dir.0);
    let now = Instant::now();
    store.set("demo:mouse", "Demo mouse", "report_rate", json!(500), now);
    store.flush().unwrap();
    store.set("demo:mouse", "Demo mouse", "report_rate", json!(500), now);
    assert_eq!(store.deadline(), None);
}

#[test]
fn null_values_are_kept() {
    let dir = TempDir::new();
    let mut store = Store::open(&dir.0);
    store.set(
        "demo:rival",
        "Demo Rival",
        "reactive",
        Value::Null,
        Instant::now(),
    );
    store.flush().unwrap();
    let store = Store::open(&dir.0);
    assert_eq!(
        Value::Object(store.values("demo:rival")),
        json!({"reactive": null})
    );
}

#[test]
fn the_write_is_atomic_and_leaves_no_temporary_file() {
    let dir = TempDir::new();
    let mut store = Store::open(&dir.0);
    store.set(
        "demo:mouse",
        "Demo mouse",
        "report_rate",
        json!(500),
        Instant::now(),
    );
    store.flush().unwrap();
    assert_eq!(dir.names(), [FILE]);
}

#[test]
fn a_failed_write_leaves_the_old_file_whole() {
    let dir = TempDir::new();
    let mut store = Store::open(&dir.0);
    store.set(
        "demo:mouse",
        "Demo mouse",
        "report_rate",
        json!(500),
        Instant::now(),
    );
    store.flush().unwrap();
    let before = std::fs::read_to_string(dir.file()).unwrap();

    // Something in the way of the temporary file makes the write fail.
    std::fs::create_dir(dir.0.join(format!("{FILE}.tmp"))).unwrap();
    store.set(
        "demo:mouse",
        "Demo mouse",
        "report_rate",
        json!(250),
        Instant::now(),
    );
    assert!(store.flush().is_err());
    assert_eq!(std::fs::read_to_string(dir.file()).unwrap(), before);
    assert!(store.deadline().is_some(), "still unsaved, to try again");
}

#[test]
fn the_directory_is_created_on_the_first_write() {
    let dir = TempDir::new();
    let nested = dir.0.join("famulus");
    let mut store = Store::open(&nested);
    assert!(!nested.exists(), "reading creates nothing");
    store.set(
        "demo:mouse",
        "Demo mouse",
        "report_rate",
        json!(500),
        Instant::now(),
    );
    store.flush().unwrap();
    assert!(nested.join(FILE).exists());
}

#[test]
fn a_memory_store_keeps_values_but_writes_nothing() {
    let mut store = Store::memory();
    store.set(
        "demo:mouse",
        "Demo mouse",
        "report_rate",
        json!(500),
        Instant::now(),
    );
    assert_eq!(
        Value::Object(store.values("demo:mouse")),
        json!({"report_rate": 500})
    );
    assert_eq!(store.deadline(), None, "nothing to write, so no timer");
    store.flush().unwrap();
}

// Devices seen with nothing stored

#[test]
fn a_touched_device_is_kept_with_no_values() {
    let dir = TempDir::new();
    let mut store = Store::open(&dir.0);
    assert!(!store.has("steelseries:rival-3"));
    store.touch("steelseries:rival-3", "SteelSeries Rival 3", Instant::now());
    assert!(store.has("steelseries:rival-3"));
    assert!(store.deadline().is_some(), "a change to write");
    store.flush().unwrap();
    assert_eq!(
        dir.read()["devices"]["steelseries:rival-3"],
        json!({"name": "SteelSeries Rival 3", "values": {}})
    );
    let reopened = Store::open(&dir.0);
    assert!(reopened.has("steelseries:rival-3"));
    assert!(reopened.values("steelseries:rival-3").is_empty());
}

#[test]
fn touching_a_stored_device_keeps_its_values_and_writes_nothing() {
    let dir = TempDir::new();
    let mut store = Store::open(&dir.0);
    let now = Instant::now();
    store.set("x:y", "X", "dpi", json!(800), now);
    store.flush().unwrap();
    store.touch("x:y", "X", now);
    assert_eq!(store.deadline(), None, "nothing changed");
    assert_eq!(store.values("x:y")["dpi"], json!(800));
}
