// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use famulus_model::{Battery, BatteryState, DeviceInfo, DeviceKind, SupportLevel};
use slint::Model;

fn row(control: Control) -> Row {
    Row {
        id: "s".into(),
        label: "Setting".into(),
        description: "What it does".into(),
        control,
        enabled: true,
        pending: true,
        error: Some("It failed".into()),
        notes: vec!["One".into(), "Two".into()],
    }
}

fn texts(model: &slint::ModelRc<slint::SharedString>) -> Vec<String> {
    model.iter().map(String::from).collect()
}

#[test]
fn a_row_carries_its_label_state_error_and_notes() {
    let data = row_data(&row(Control::Action));
    assert_eq!(data.id, "s");
    assert_eq!(data.label, "Setting");
    assert_eq!(data.description, "What it does");
    assert_eq!(data.kind, ControlKind::Action);
    assert!(data.enabled && data.pending);
    assert_eq!(data.error, "It failed");
    assert_eq!(texts(&data.notes), ["One", "Two"]);
}

#[test]
fn a_choice_without_a_value_has_no_index() {
    let labels = vec!["500 Hz".to_string(), "1000 Hz".to_string()];
    let none = row_data(&row(Control::Choice {
        labels: labels.clone(),
        index: None,
    }));
    assert_eq!(none.kind, ControlKind::Choice);
    assert_eq!((none.choice_index, none.has_value), (-1, false));
    assert_eq!(texts(&none.choices), labels);
    let some = row_data(&row(Control::Choice {
        labels,
        index: Some(1),
    }));
    assert_eq!((some.choice_index, some.has_value), (1, true));
}

#[test]
fn toggles_ranges_and_text_carry_their_values() {
    let off = row_data(&row(Control::Toggle(None)));
    assert_eq!(
        (off.kind, off.checked, off.has_value),
        (ControlKind::Toggle, false, false)
    );
    let on = row_data(&row(Control::Toggle(Some(true))));
    assert!(on.checked && on.has_value);
    let range = row_data(&row(Control::Range {
        minimum: 0,
        maximum: 90,
        step: 5,
        value: Some(30),
        unit: " min".into(),
    }));
    assert_eq!(range.kind, ControlKind::Range);
    assert_eq!(
        (range.minimum, range.maximum, range.step, range.value),
        (0.0, 90.0, 5.0, 30.0)
    );
    assert_eq!(range.unit, " min");
    assert!(range.has_value);
    let unset = row_data(&row(Control::Range {
        minimum: 10,
        maximum: 90,
        step: 5,
        value: None,
        unit: String::new(),
    }));
    assert!(!unset.has_value);
    assert_eq!(unset.value, 10.0, "an unset slider rests at its minimum");
    let text = row_data(&row(Control::Text("desk".into())));
    assert_eq!((text.kind, text.text.as_str()), (ControlKind::Text, "desk"));
}

#[test]
fn a_summary_carries_its_text_and_any_swatch() {
    let plain = row_data(&row(Control::Summary {
        text: "X=800,Y=800".into(),
        swatch: None,
    }));
    assert_eq!(plain.kind, ControlKind::Summary);
    assert_eq!(plain.text, "X=800,Y=800");
    assert!(!plain.has_swatch);
    let red = row_data(&row(Control::Summary {
        text: "#ff0000".into(),
        swatch: Some("#ff0000".into()),
    }));
    assert!(red.has_swatch);
    assert_eq!(red.swatch, slint::Color::from_rgb_u8(0xff, 0, 0));
}

fn status(battery: Option<Battery>) -> DeviceStatus {
    DeviceStatus {
        info: DeviceInfo {
            id: "m".into(),
            name: "Mouse".into(),
            kind: DeviceKind::Mouse,
            driver: "demo".into(),
            support: SupportLevel::Verified,
            via: None,
        },
        online: true,
        battery,
    }
}

#[test]
fn a_sidebar_row_shows_the_battery_level_and_charging() {
    let charging = device_row(
        &status(Some(Battery {
            level: Some(40),
            state: BatteryState::Charging,
            voltage_mv: None,
        })),
        true,
    );
    assert_eq!(
        (charging.id.as_str(), charging.name.as_str()),
        ("m", "Mouse")
    );
    assert!(charging.online && charging.selected);
    assert!(charging.has_battery);
    assert_eq!((charging.battery_known, charging.battery_level), (true, 40));
    assert!(charging.charging);
    assert_eq!(charging.battery_text, "40%");
    let volts = device_row(
        &status(Some(Battery {
            level: None,
            state: BatteryState::Discharging,
            voltage_mv: Some(3900),
        })),
        false,
    );
    assert!(
        volts.has_battery && !volts.battery_known,
        "a voltage alone is no level"
    );
    assert_eq!(volts.battery_text, "3900 mV");
    let none = device_row(&status(None), false);
    assert!(!none.has_battery && none.battery_text.is_empty());
}

fn numbers(model: &slint::VecModel<i32>) -> Vec<i32> {
    model.iter().collect()
}

#[test]
fn sync_rebuilds_only_the_rows_that_changed_unless_the_page_is_fresh() {
    let model = slint::VecModel::default();
    let mut last = Vec::new();
    let built = std::cell::Cell::new(0);
    let data = |n: &i32| {
        built.set(built.get() + 1);
        n * 10
    };
    sync(&model, &mut last, vec![1, 2, 3], false, data);
    assert_eq!((numbers(&model), built.take()), (vec![10, 20, 30], 3));
    sync(&model, &mut last, vec![1, 5, 3], false, data);
    assert_eq!(
        (numbers(&model), built.take()),
        (vec![10, 50, 30], 1),
        "one row changed"
    );
    sync(&model, &mut last, vec![1, 5], false, data);
    assert_eq!(
        (numbers(&model), built.take()),
        (vec![10, 50], 2),
        "a new length rebuilds"
    );
    // Another device or tab: the same rows are rebuilt, so nothing typed into
    // one page's field is left in the next's.
    sync(&model, &mut last, vec![1, 5], true, data);
    assert_eq!(
        (numbers(&model), built.take()),
        (vec![10, 50], 2),
        "fresh rebuilds"
    );
}
