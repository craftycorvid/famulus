// SPDX-License-Identifier: GPL-3.0-or-later
//! The JSON shapes of the device types and the M1 setting fields.

use famulus_model::{
    Battery, BatteryState, DeviceInfo, DeviceKind, DeviceStatus, Group, Kind, Persistence,
    SettingSpec, Snapshot, SupportLevel,
};
use serde_json::{Map, json};

fn status() -> DeviceStatus {
    DeviceStatus {
        info: DeviceInfo {
            id: "demo:mouse".into(),
            name: "PRO X SUPERLIGHT (demo)".into(),
            kind: DeviceKind::Mouse,
            driver: "demo".into(),
            support: SupportLevel::Verified,
            via: None,
        },
        online: true,
        battery: Some(Battery {
            level: Some(73),
            state: BatteryState::Discharging,
            voltage_mv: Some(3900),
        }),
    }
}

#[test]
fn a_device_status_is_flat() {
    let value = serde_json::to_value(status()).unwrap();
    assert_eq!(
        value,
        json!({
            "id": "demo:mouse",
            "name": "PRO X SUPERLIGHT (demo)",
            "kind": "mouse",
            "driver": "demo",
            "support": "verified",
            "via": null,
            "online": true,
            "battery": {"level": 73, "state": "discharging", "voltage_mv": 3900}
        })
    );
    assert_eq!(
        serde_json::from_value::<DeviceStatus>(value).unwrap(),
        status()
    );
}

#[test]
fn every_kind_and_support_level_has_a_lowercase_name() {
    let kinds = [
        (DeviceKind::Mouse, "mouse"),
        (DeviceKind::Keyboard, "keyboard"),
        (DeviceKind::Headset, "headset"),
        (DeviceKind::Receiver, "receiver"),
        (DeviceKind::Other, "other"),
    ];
    for (kind, name) in kinds {
        assert_eq!(serde_json::to_value(kind).unwrap(), json!(name));
    }
    let levels = [
        (SupportLevel::Verified, "verified"),
        (SupportLevel::Reported, "reported"),
        (SupportLevel::Untested, "untested"),
    ];
    for (level, name) in levels {
        assert_eq!(serde_json::to_value(level).unwrap(), json!(name));
    }
}

#[test]
fn a_snapshot_adds_details_settings_and_values() {
    let snapshot = Snapshot {
        status: status(),
        details: vec![("Connection".into(), "Lightspeed receiver".into())],
        settings: vec![SettingSpec::new(
            "hires",
            "Scroll wheel high resolution",
            Kind::Toggle,
            Group::Input,
        )],
        values: Map::from_iter([("hires".to_string(), json!(true))]),
    };
    let value = serde_json::to_value(&snapshot).unwrap();
    assert_eq!(value["id"], json!("demo:mouse"));
    assert_eq!(value["online"], json!(true));
    assert_eq!(
        value["details"],
        json!([["Connection", "Lightspeed receiver"]])
    );
    assert_eq!(value["settings"][0]["id"], json!("hires"));
    assert_eq!(value["values"], json!({"hires": true}));
    assert_eq!(serde_json::from_value::<Snapshot>(value).unwrap(), snapshot);
}

#[test]
fn persistence_and_role_are_left_out_when_volatile_and_absent() {
    let plain = SettingSpec::new("hires", "High resolution", Kind::Toggle, Group::Input);
    let value = serde_json::to_value(&plain).unwrap();
    assert!(value.get("persistence").is_none(), "{value}");
    assert!(value.get("role").is_none(), "{value}");

    let stored = plain.clone().persistence(Persistence::Host).role("dpi");
    let value = serde_json::to_value(&stored).unwrap();
    assert_eq!(value["persistence"], json!("host"));
    assert_eq!(value["role"], json!("dpi"));
    assert_eq!(
        serde_json::from_value::<SettingSpec>(value).unwrap(),
        stored
    );

    let flash = serde_json::to_value(plain.persistence(Persistence::Flash)).unwrap();
    assert_eq!(flash["persistence"], json!("flash"));
}

#[test]
fn a_default_is_left_out_when_absent_and_round_trips_when_set() {
    let plain = SettingSpec::new(
        "polling_rate",
        "Polling rate",
        Kind::Choice,
        Group::Performance,
    );
    let value = serde_json::to_value(&plain).unwrap();
    assert!(value.get("default").is_none(), "{value}");
    assert_eq!(plain.default, None);

    let with = plain.default_value(json!(1000));
    let value = serde_json::to_value(&with).unwrap();
    assert_eq!(value["default"], json!(1000));
    assert_eq!(serde_json::from_value::<SettingSpec>(value).unwrap(), with);
}

#[test]
fn a_gradient_is_named_gradient() {
    assert_eq!(
        serde_json::to_value(Kind::Gradient).unwrap(),
        json!("gradient")
    );
}

#[test]
fn a_spec_without_persistence_reads_as_volatile() {
    let mut value =
        serde_json::to_value(SettingSpec::new("x", "X", Kind::Toggle, Group::Other)).unwrap();
    value.as_object_mut().unwrap().remove("persistence");
    let spec: SettingSpec = serde_json::from_value(value).unwrap();
    assert_eq!(spec.persistence, Persistence::Volatile);
    assert_eq!(spec.role, None);
}

#[test]
fn a_battery_summary_gives_level_and_state() {
    let battery = |level, state, voltage_mv| Battery {
        level,
        state,
        voltage_mv,
    };
    let cases = [
        (battery(Some(73), BatteryState::Discharging, None), "73%"),
        (battery(Some(73), BatteryState::Unknown, Some(3900)), "73%"),
        (
            battery(Some(40), BatteryState::Charging, None),
            "40% charging",
        ),
        (battery(Some(100), BatteryState::Full, None), "100% full"),
        (battery(None, BatteryState::Charging, None), "charging"),
        (
            battery(None, BatteryState::Discharging, Some(3900)),
            "3900 mV",
        ),
        (battery(None, BatteryState::Unknown, None), "unknown"),
    ];
    for (battery, text) in cases {
        assert_eq!(battery.summary(), text, "{battery:?}");
    }
}

#[test]
fn choice_label_finds_a_value_label() {
    let spec = SettingSpec::new("r", "Rate", Kind::Choice, Group::Performance)
        .choices(vec![famulus_model::Choice(json!(1000), "1000 Hz".into())]);
    assert_eq!(spec.choice_label(&json!(1000)), Some("1000 Hz"));
    assert_eq!(spec.choice_label(&json!(500)), None);
}
