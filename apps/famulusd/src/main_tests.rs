// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use famulus_drivers::DeviceDesc;
use famulus_model::{Connection, DeviceKind, SupportLevel};
use serde_json::json;

fn args(list: &[&str]) -> Option<Args> {
    parse(&list.iter().map(OsString::from).collect::<Vec<_>>())
}

fn run(tray: bool, demo: bool, record: Option<&str>) -> Option<Args> {
    Some(Args::Run {
        tray,
        demo,
        record: record.map(PathBuf::from),
    })
}

#[test]
fn run_flags_combine_in_any_order() {
    assert_eq!(args(&[]), run(true, false, None));
    assert_eq!(args(&["--no-tray"]), run(false, false, None));
    assert_eq!(args(&["--demo"]), run(true, true, None));
    assert_eq!(args(&["--no-tray", "--demo"]), run(false, true, None));
    assert_eq!(args(&["--demo", "--no-tray"]), run(false, true, None));
    assert_eq!(args(&["--record", "rec"]), run(true, false, Some("rec")));
    assert_eq!(
        args(&["--record", "rec", "--no-tray"]),
        run(false, false, Some("rec"))
    );
    assert_eq!(
        args(&["--no-tray", "--record", "rec"]),
        run(false, false, Some("rec"))
    );
}

#[test]
fn version_and_help_stand_alone() {
    assert_eq!(args(&["--version"]), Some(Args::Version));
    assert_eq!(args(&["-V"]), Some(Args::Version));
    assert_eq!(args(&["--help"]), Some(Args::Help));
    assert_eq!(args(&["-h"]), Some(Args::Help));
    assert_eq!(args(&["--help", "--demo"]), None);
}

#[test]
fn anything_else_is_a_usage_error() {
    for bad in [
        &["--demo", "--demo"][..],
        &["--no-tray", "--no-tray"],
        &["--record"],
        &["--record", "a", "--record", "b"],
        &["--record", "--demo"],
        &["--bogus"],
        &["demo"],
    ] {
        assert_eq!(args(bad), None, "{bad:?}");
    }
}

#[test]
fn recording_the_demo_is_a_usage_error() {
    // The demo has no HID traffic to record.
    assert_eq!(args(&["--demo", "--record", "rec"]), None);
}

fn aerox9() -> DeviceDesc {
    DeviceDesc {
        key: "aerox-9-wireless".into(),
        name: "SteelSeries Aerox 9 Wireless".into(),
        kind: DeviceKind::Mouse,
        support: SupportLevel::Verified,
        via: None,
        connection: Some(Connection::Wireless),
        details: Vec::new(),
        settings: Vec::new(),
    }
}

#[test]
fn rivalcfgs_values_are_imported_for_steelseries_mice_but_never_in_the_demo() {
    let dir = std::env::temp_dir().join(format!("famulusd-main-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("1038_1858.device.json"),
        r#"{"default": {"polling_rate": 500}}"#,
    )
    .unwrap();
    let real = importer(false, Some(dir.clone()));
    let imported = real("steelseries", &aerox9());
    let demo = importer(true, Some(dir.clone()))("steelseries", &aerox9());
    let nowhere = importer(false, None)("steelseries", &aerox9());
    let other_driver = real("demo", &aerox9());
    std::fs::remove_dir_all(&dir).unwrap();

    assert_eq!(
        serde_json::Value::Object(imported),
        json!({"polling_rate": 500})
    );
    assert!(demo.is_empty(), "the demo imports nothing");
    assert!(
        nowhere.is_empty(),
        "no rivalcfg directory, nothing to import"
    );
    assert!(other_driver.is_empty(), "only SteelSeries mice");
}
