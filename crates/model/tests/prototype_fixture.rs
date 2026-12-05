// SPDX-License-Identifier: GPL-3.0-or-later
//! The Rust model must read and re-write exactly what the prototype's
//! `famulus/wire.py` produces. The fixture comes from
//! `tools/fixtures/export_prototype.py`.

use famulus_model::{Battery, BatteryState, Group, Kind, SettingSpec};
use serde_json::{Value, json};

fn devices() -> Vec<Value> {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/prototype_demo.json")).unwrap();
    fixture["devices"].as_array().unwrap().clone()
}

#[test]
fn every_prototype_setting_spec_round_trips() {
    let mut count = 0;
    for device in devices() {
        for spec in device["settings"].as_array().unwrap() {
            let parsed: SettingSpec = serde_json::from_value(spec.clone())
                .unwrap_or_else(|e| panic!("{}: {e}", spec["id"]));
            assert_eq!(
                serde_json::to_value(&parsed).unwrap(),
                *spec,
                "{}",
                spec["id"]
            );
            count += 1;
        }
    }
    assert_eq!(count, 12, "fixture changed: update this count deliberately");
}

#[test]
fn every_prototype_battery_round_trips() {
    for device in devices() {
        let battery = &device["battery"];
        let parsed: Option<Battery> = serde_json::from_value(battery.clone()).unwrap();
        assert_eq!(serde_json::to_value(&parsed).unwrap(), *battery);
    }
}

#[test]
fn fixture_covers_every_kind_but_text() {
    let mut kinds: Vec<Kind> = devices()
        .iter()
        .flat_map(|d| d["settings"].as_array().unwrap().clone())
        .map(|s| serde_json::from_value(s["kind"].clone()).unwrap())
        .collect();
    kinds.sort_by_key(|k| format!("{k:?}"));
    kinds.dedup();
    assert_eq!(kinds.len(), 8, "{kinds:?}");
    assert!(!kinds.contains(&Kind::Text));
}

#[test]
fn enums_use_the_prototype_spellings() {
    assert_eq!(serde_json::to_value(Kind::Text).unwrap(), json!("text"));
    assert_eq!(
        serde_json::to_value(Kind::ChoiceMap).unwrap(),
        json!("choice_map")
    );
    assert_eq!(
        serde_json::to_value(Kind::DpiPresets).unwrap(),
        json!("dpi_presets")
    );
    // Groups travel by Python enum *name*, not their display value.
    assert_eq!(serde_json::to_value(Group::Input).unwrap(), json!("INPUT"));
    assert_eq!(
        serde_json::to_value(BatteryState::Discharging).unwrap(),
        json!("discharging")
    );
}

#[test]
fn unknown_fields_are_rejected() {
    let mut spec = devices()[0]["settings"][0].clone();
    spec["surprise"] = json!(1);
    assert!(serde_json::from_value::<SettingSpec>(spec).is_err());
}
