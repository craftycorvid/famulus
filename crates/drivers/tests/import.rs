// SPDX-License-Identifier: GPL-3.0-or-later
//! The one-time import of rivalcfg's last-written values (m1-steelseries
//! criterion 9), from temporary rivalcfg directories only.

use famulus_drivers::steelseries::import::{Imported, import, rivalcfg_dir};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

const AEROX9: &str = "aerox-9-wireless";
const AEROX9_DONGLE: &str = "1038_1858.device.json";
const AEROX9_WIRED: &str = "1038_185a.device.json";
const RIVAL3_GEN2: &str = "rival-3-gen-2";
const RIVAL3_GEN2_FILE: &str = "1038_1870.device.json";
const RIVAL310: &str = "rival-310";
const RIVAL310_FILE: &str = "1038_1720.device.json";

/// A rivalcfg directory of its own, removed afterwards.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "famulus-import-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// Writes a settings file as rivalcfg does: one "default" profile.
    fn settings(&self, name: &str, values: Value) -> PathBuf {
        self.raw(name, &json!({ "default": values }).to_string())
    }

    fn raw(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn modified(path: &Path, at: SystemTime) {
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

/// Imports for `key`, expecting no warnings.
fn clean(dir: &TempDir, key: &str) -> serde_json::Map<String, Value> {
    let Imported { values, warnings } = import(&dir.0, key);
    assert!(warnings.is_empty(), "{warnings:?}");
    values
}

/// What a rivalcfg directory holds: names, contents and modification times.
fn snapshot(dir: &Path) -> Vec<(OsString, Vec<u8>, SystemTime)> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let meta = entry.metadata().unwrap();
            (
                entry.file_name(),
                fs::read(entry.path()).unwrap(),
                meta.modified().unwrap(),
            )
        })
        .collect();
    files.sort();
    files
}

// Where

#[test]
fn rivalcfgs_directory_is_xdg_config_home_then_home_dot_config() {
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            pairs
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| OsString::from(v))
        }
    };
    let both: &'static [(&str, &str)] = if cfg!(windows) {
        &[("XDG_CONFIG_HOME", "/xdg"), ("USERPROFILE", "/home")]
    } else {
        &[("XDG_CONFIG_HOME", "/xdg"), ("HOME", "/home")]
    };
    assert_eq!(
        rivalcfg_dir(&env(both)),
        Some(Path::new("/xdg").join("rivalcfg"))
    );
    let empty_xdg: &'static [(&str, &str)] = if cfg!(windows) {
        &[("XDG_CONFIG_HOME", ""), ("USERPROFILE", "/home")]
    } else {
        &[("XDG_CONFIG_HOME", ""), ("HOME", "/home")]
    };
    assert_eq!(
        rivalcfg_dir(&env(empty_xdg)),
        Some(Path::new("/home").join(".config").join("rivalcfg")),
        "an empty XDG_CONFIG_HOME counts as unset; home is {home}"
    );
    assert_eq!(rivalcfg_dir(&env(&[])), None);
}

// Conversions

#[test]
fn values_come_over_in_famulus_form() {
    let dir = TempDir::new();
    dir.settings(
        AEROX9_DONGLE,
        json!({
            "sensitivity": "400, 800,1600",
            "polling_rate": "500",
            "z1_color": "Red",
            "z2_color": "#0f0",
            "z3_color": [0, 0, 255],
            "reactive_color": "disable",
            "sleep_timer": 10,
            "dim_timer": 60,
            "default_lighting": "rainbow",
        }),
    );
    let values = clean(&dir, AEROX9);
    assert_eq!(
        Value::Object(values),
        json!({
            "sensitivity": [400, 800, 1600],
            "polling_rate": 500,
            "z1_color": "#ff0000",
            "z2_color": "#00ff00",
            "z3_color": "#0000ff",
            "reactive_color": null,
            "sleep_timer": 10,
            "dim_timer": 60,
            "default_lighting": "rainbow",
        })
    );
}

#[test]
fn dpi_presets_come_as_a_string_a_list_or_a_number() {
    let cases = [
        (json!("800,1600"), json!([800, 1600])),
        (json!(["800", 1600]), json!([800, 1600])),
        (json!(1200), json!([1200])),
        (json!(1200.0), json!([1200])),
    ];
    for (stored, expected) in cases {
        let dir = TempDir::new();
        dir.settings(AEROX9_DONGLE, json!({ "sensitivity": stored }));
        assert_eq!(clean(&dir, AEROX9)["sensitivity"], expected, "{stored}");
    }
}

#[test]
fn xy_dpi_presets_need_the_same_dpi_on_both_axes() {
    let dir = TempDir::new();
    dir.settings(
        RIVAL3_GEN2_FILE,
        json!({ "sensitivity": "800:800, 1600:1600" }),
    );
    assert_eq!(clean(&dir, RIVAL3_GEN2)["sensitivity"], json!([800, 1600]));
    dir.settings(
        RIVAL3_GEN2_FILE,
        json!({ "sensitivity": [[400, 400], 800] }),
    );
    assert_eq!(clean(&dir, RIVAL3_GEN2)["sensitivity"], json!([400, 800]));
    dir.settings(RIVAL3_GEN2_FILE, json!({ "sensitivity": "800:1600" }));
    let Imported { values, warnings } = import(&dir.0, RIVAL3_GEN2);
    assert!(values.is_empty());
    assert_eq!(warnings.len(), 1, "{warnings:?}");
}

fn rival3_buttons(changes: &[(&str, &str)]) -> Value {
    let mut map = vec![
        ["button1", "button1"],
        ["button2", "button2"],
        ["button3", "button3"],
        ["button4", "button4"],
        ["button5", "button5"],
        ["button6", "dpi"],
        ["scrollup", "scrollup"],
        ["scrolldown", "scrolldown"],
    ];
    for (button, choice) in changes {
        map.iter_mut().find(|pair| pair[0] == *button).unwrap()[1] = choice;
    }
    json!(map)
}

#[test]
fn buttons_come_from_rivalcfgs_strings_and_dicts() {
    let cases = [
        (
            json!("buttons(Button2=PgUp; button3=disable; button6=default; layout=QWERTY)"),
            rival3_buttons(&[("button2", "pageup"), ("button3", "disabled")]),
        ),
        (json!("default"), rival3_buttons(&[])),
        (
            json!({"buttons": {"button1": "MUTE", "button3": "Disable"}}),
            rival3_buttons(&[("button1", "mute"), ("button3", "disabled")]),
        ),
    ];
    for (stored, expected) in cases {
        let dir = TempDir::new();
        dir.settings(RIVAL3_GEN2_FILE, json!({ "buttons_mapping": stored }));
        assert_eq!(
            clean(&dir, RIVAL3_GEN2)["buttons_mapping"],
            expected,
            "{stored}"
        );
    }
}

#[test]
fn buttons_rivalcfg_would_refuse_are_dropped() {
    for stored in [
        json!("buttons(button9=button1)"),
        json!("buttons(button1=nothing)"),
        json!("buttons(button1=a; layout=azerty)"),
        json!("buttons(button1"),
        // This mouse has no scroll-down action, so no alias for one.
        json!({"buttons": {"scrolldown": "scrolldn"}}),
    ] {
        let dir = TempDir::new();
        dir.settings(RIVAL3_GEN2_FILE, json!({ "buttons_mapping": stored }));
        let Imported { values, warnings } = import(&dir.0, RIVAL3_GEN2);
        assert!(values.is_empty(), "{stored}: {values:?}");
        assert_eq!(warnings.len(), 1, "{stored}: {warnings:?}");
    }
}

#[test]
fn gradients_come_from_rivalcfgs_strings_dicts_and_colours() {
    let cases = [
        (
            json!("rgbgradient(duration=2000; colors=0%: red, 50%: #00f)"),
            json!({"duration": 2000, "stops": [[0, "#ff0000"], [50, "#0000ff"]]}),
        ),
        (
            json!("rgbgradient(colors=0: aqua)"),
            json!({"duration": 1000, "stops": [[0, "#00ffff"]]}),
        ),
        (
            json!({"duration": 500, "colors": [
                {"pos": 0, "color": "red"},
                {"pos": 100, "color": [0, 0, 255]}
            ]}),
            json!({"duration": 500, "stops": [[0, "#ff0000"], [100, "#0000ff"]]}),
        ),
        (json!("teal"), json!("#008080")),
        (json!([1, 2, 3]), json!("#010203")),
    ];
    for (stored, expected) in cases {
        let dir = TempDir::new();
        dir.settings(RIVAL310_FILE, json!({ "logo_color": stored }));
        assert_eq!(clean(&dir, RIVAL310)["logo_color"], expected, "{stored}");
    }
}

// Drops

#[test]
fn values_that_dont_convert_or_fit_are_dropped_with_a_warning_each() {
    let dir = TempDir::new();
    dir.settings(
        AEROX9_DONGLE,
        json!({
            "polling_rate": 300,
            "z1_color": "notacolour",
            "z2_color": [0, 0, 256],
            "sensitivity": "800,abc",
            "nonsense": 1,
            "rainbow_effect": null,
            "dim_timer": 30,
        }),
    );
    let Imported { values, warnings } = import(&dir.0, AEROX9);
    assert_eq!(Value::Object(values), json!({ "dim_timer": 30 }));
    assert_eq!(warnings.len(), 6, "{warnings:#?}");
    for setting in [
        "polling_rate",
        "z1_color",
        "z2_color",
        "sensitivity",
        "nonsense",
        "rainbow_effect",
    ] {
        let found: Vec<_> = warnings.iter().filter(|w| w.contains(setting)).collect();
        assert_eq!(found.len(), 1, "one warning for {setting}: {warnings:#?}");
        assert!(found[0].contains(AEROX9_DONGLE), "{}", found[0]);
    }
}

#[test]
fn a_broken_file_is_one_warning() {
    let dir = TempDir::new();
    dir.raw(AEROX9_DONGLE, "{ not json");
    let Imported { values, warnings } = import(&dir.0, AEROX9);
    assert!(values.is_empty());
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains(AEROX9_DONGLE), "{warnings:?}");

    dir.raw(AEROX9_DONGLE, r#"{"gaming": {"polling_rate": 500}}"#);
    let Imported { values, warnings } = import(&dir.0, AEROX9);
    assert!(values.is_empty());
    assert_eq!(warnings.len(), 1, "no default profile: {warnings:?}");
}

#[test]
fn no_file_no_model_nothing_to_import() {
    let dir = TempDir::new();
    assert!(clean(&dir, AEROX9).is_empty());
    dir.settings(AEROX9_DONGLE, json!({ "polling_rate": 500 }));
    assert!(clean(&dir, "not-a-mouse").is_empty());
    let missing = dir.0.join("missing");
    let Imported { values, warnings } = import(&missing, AEROX9);
    assert!(values.is_empty() && warnings.is_empty());
}

// Two connections

#[test]
fn the_newer_file_wins_for_a_mouse_with_two_connections() {
    let dir = TempDir::new();
    let wired = dir.settings(
        AEROX9_WIRED,
        json!({ "polling_rate": 125, "z1_color": "red" }),
    );
    let dongle = dir.settings(AEROX9_DONGLE, json!({ "polling_rate": 500 }));
    let then = SystemTime::now() - Duration::from_secs(3600);
    modified(&wired, then);
    modified(&dongle, then + Duration::from_secs(60));
    assert_eq!(
        Value::Object(clean(&dir, AEROX9)),
        json!({ "polling_rate": 500 }),
        "the whole newer file, nothing from the older"
    );
    modified(&wired, then + Duration::from_secs(120));
    assert_eq!(
        Value::Object(clean(&dir, AEROX9)),
        json!({ "polling_rate": 125, "z1_color": "#ff0000" })
    );
}

// Read-only

#[test]
fn rivalcfgs_directory_is_left_untouched() {
    let dir = TempDir::new();
    dir.settings(AEROX9_WIRED, json!({ "polling_rate": 125 }));
    dir.settings(
        AEROX9_DONGLE,
        json!({ "polling_rate": 300, "z1_color": "red" }),
    );
    dir.raw(RIVAL310_FILE, "{ not json");
    let before = snapshot(&dir.0);
    import(&dir.0, AEROX9);
    import(&dir.0, RIVAL310);
    assert_eq!(snapshot(&dir.0), before);
}
