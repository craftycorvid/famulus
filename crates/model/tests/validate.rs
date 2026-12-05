// SPDX-License-Identifier: GPL-3.0-or-later
//! `SettingSpec::validate`: one test per rule, each with values that pass and
//! values that fail. The daemon runs it before any driver sees a value, and
//! famulusctl runs it before sending one.

use famulus_model::{Choice, Group, Kind, SettingSpec};
use serde_json::{Value, json};

fn spec(kind: Kind) -> SettingSpec {
    SettingSpec::new("s", "Setting", kind, Group::Other)
}

#[track_caller]
fn ok(spec: &SettingSpec, value: Value) -> Value {
    spec.validate(&value)
        .unwrap_or_else(|e| panic!("{value} should be valid for {:?}: {e}", spec.kind))
}

#[track_caller]
fn bad(spec: &SettingSpec, value: Value) -> String {
    match spec.validate(&value) {
        Ok(v) => panic!("{value} should be invalid for {:?}, got {v}", spec.kind),
        Err(reason) => {
            assert!(!reason.is_empty(), "a reason is required");
            reason
        }
    }
}

#[test]
fn a_toggle_takes_a_bool() {
    let s = spec(Kind::Toggle);
    assert_eq!(ok(&s, json!(true)), json!(true));
    assert_eq!(ok(&s, json!(false)), json!(false));
    for v in [json!(1), json!("on"), Value::Null] {
        bad(&s, v);
    }
}

#[test]
fn a_choice_takes_one_of_its_values() {
    let s = spec(Kind::Choice).choices(vec![
        Choice(json!(125), "125 Hz".into()),
        Choice(json!(1000), "1000 Hz".into()),
    ]);
    assert_eq!(ok(&s, json!(1000)), json!(1000));
    bad(&s, json!(500));
    bad(&s, json!("1000 Hz")); // a label is not a value
    bad(&s, Value::Null);
}

#[test]
fn a_range_takes_an_integer_within_bounds_on_the_step() {
    let s = spec(Kind::Range).range(0, 90, 5);
    assert_eq!(ok(&s, json!(0)), json!(0));
    assert_eq!(ok(&s, json!(90)), json!(90));
    assert_eq!(ok(&s, json!(35)), json!(35));
    assert!(bad(&s, json!(91)).contains("90"), "names the bound");
    bad(&s, json!(-5));
    assert!(bad(&s, json!(33)).contains('5'), "names the step");
    bad(&s, json!(30.5));
    bad(&s, json!("30"));
}

#[test]
fn a_range_step_counts_from_its_minimum() {
    let s = spec(Kind::Range).range(100, 18000, 100);
    ok(&s, json!(1600));
    let s = spec(Kind::Range).range(-12, 12, 3);
    ok(&s, json!(-9));
    bad(&s, json!(-10));
}

fn eq() -> SettingSpec {
    spec(Kind::MultiRange).range(-12, 12, 1).keys(vec![
        (json!(0), "32".into()),
        (json!(1), "64".into()),
        (json!(2), "125".into()),
    ])
}

#[test]
fn a_multi_range_takes_every_key_once_in_range_and_in_key_order() {
    let s = eq();
    assert_eq!(
        ok(&s, json!([[2, 3], [0, -12], [1, 12]])),
        json!([[0, -12], [1, 12], [2, 3]]),
        "normalized to the spec's key order"
    );
    assert!(
        bad(&s, json!([[0, 0], [1, 0]])).contains("125"),
        "names the missing key"
    );
    bad(&s, json!([[0, 0], [1, 0], [2, 0], [0, 1]])); // a key twice
    bad(&s, json!([[0, 0], [1, 0], [2, 0], [3, 0]])); // an unknown key
    bad(&s, json!([[0, 0], [1, 13], [2, 0]])); // out of range
    bad(&s, json!([[0, 0], [1, "0"], [2, 0]])); // not an integer
    bad(&s, json!({"0": 0, "1": 0, "2": 0})); // pairs, not an object
    bad(&s, json!([[0, 0, 0], [1, 0], [2, 0]])); // not a pair
}

fn dpi_xy() -> SettingSpec {
    let dpi = |values: &[i64]| -> Vec<Choice> {
        values
            .iter()
            .map(|v| Choice(json!(v), v.to_string()))
            .collect()
    };
    spec(Kind::ChoiceMap)
        .keys(vec![(json!("X"), "X".into()), (json!("Y"), "Y".into())])
        .key_choices(vec![
            (json!("X"), dpi(&[400, 800, 1600])),
            (json!("Y"), dpi(&[400, 800])),
        ])
}

#[test]
fn a_choice_map_takes_every_key_once_with_one_of_its_choices() {
    let s = dpi_xy();
    assert_eq!(
        ok(&s, json!([["Y", 400], ["X", 1600]])),
        json!([["X", 1600], ["Y", 400]])
    );
    bad(&s, json!([["X", 800]])); // Y missing
    bad(&s, json!([["X", 800], ["Y", 1600]])); // 1600 isn't one of Y's choices
    bad(&s, json!([["X", 800], ["Y", 800], ["Z", 800]]));
    bad(&s, json!([["X", 800], ["X", 800], ["Y", 800]]));
    bad(&s, json!(800));
}

#[test]
fn dpi_presets_take_one_to_max_items_integers_in_range_on_the_step() {
    let s = spec(Kind::DpiPresets).range(100, 18000, 100).max_items(5);
    assert_eq!(ok(&s, json!([400, 800, 1600])), json!([400, 800, 1600]));
    ok(&s, json!([100]));
    ok(&s, json!([100, 200, 300, 400, 500]));
    assert!(bad(&s, json!([])).contains('1'));
    assert!(bad(&s, json!([100, 200, 300, 400, 500, 600])).contains('5'));
    bad(&s, json!([400, 850]));
    bad(&s, json!([400, 18100]));
    bad(&s, json!([400, "800"]));
    bad(&s, json!(400));
}

#[test]
fn a_color_takes_rrggbb_and_is_lowercased() {
    let s = spec(Kind::Color);
    assert_eq!(ok(&s, json!("#FF5500")), json!("#ff5500"));
    assert_eq!(ok(&s, json!("#00ff7f")), json!("#00ff7f"));
    for v in ["ff5500", "#f50", "#ff55001", "#gg5500", "red"] {
        bad(&s, json!(v));
    }
    bad(&s, json!(0xff5500));
}

#[test]
fn a_color_is_null_only_when_off_is_allowed() {
    assert!(bad(&spec(Kind::Color), Value::Null).contains("off"));
    assert_eq!(ok(&spec(Kind::Color).allow_off(), Value::Null), Value::Null);
}

#[test]
fn an_action_takes_null() {
    let s = spec(Kind::Action);
    assert_eq!(ok(&s, Value::Null), Value::Null);
    bad(&s, json!(true));
}

#[test]
fn text_takes_a_string() {
    let s = spec(Kind::Text);
    assert_eq!(ok(&s, json!("hello")), json!("hello"));
    bad(&s, json!(1));
    bad(&s, Value::Null);
}
