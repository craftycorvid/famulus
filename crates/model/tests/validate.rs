// SPDX-License-Identifier: GPL-3.0-or-later
//! `SettingSpec::validate`: one test per rule, each with values that pass and
//! values that fail. The daemon runs it before any driver sees a value, and
//! famulusctl runs it before sending one.

use famulus_model::{Choice, EffectSpec, Group, Kind, ParamSpec, SettingSpec};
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
fn a_choice_map_key_without_choices_of_its_own_takes_the_shared_ones() {
    // Remapping offers every key the same long list, sent once.
    let s = spec(Kind::ChoiceMap)
        .keys(vec![
            (json!(80), "Left Button".into()),
            (json!(83), "Back Button".into()),
        ])
        .choices(vec![
            Choice(json!(56), "Left Click".into()),
            Choice(json!(58), "Mouse Back Button".into()),
        ])
        .key_choices(vec![(
            json!(80),
            vec![Choice(json!(56), "Left Click".into())],
        )]);
    assert_eq!(
        ok(&s, json!([[83, 58], [80, 56]])),
        json!([[80, 56], [83, 58]])
    );
    // Back takes the shared choices; Left only its own.
    assert_eq!(
        ok(&s, json!([[80, 56], [83, 56]])),
        json!([[80, 56], [83, 56]])
    );
    let reason = bad(&s, json!([[80, 58], [83, 58]]));
    assert!(reason.contains("Left Button"), "{reason}");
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

fn gradient() -> SettingSpec {
    spec(Kind::Gradient).range(100, 30000, 1).max_items(3)
}

#[test]
fn a_gradient_takes_a_steady_colour() {
    let s = gradient();
    assert_eq!(ok(&s, json!("#FF0000")), json!("#ff0000"));
    for v in [json!("red"), json!("#f00"), Value::Null, json!(0xff0000)] {
        bad(&s, v);
    }
}

#[test]
fn a_gradient_takes_a_duration_and_stops_and_is_lowercased() {
    let s = gradient();
    let value =
        json!({"duration": 1000, "stops": [[0, "#FF0000"], [50, "#00ff00"], [100, "#0000Ff"]]});
    assert_eq!(
        ok(&s, value),
        json!({"duration": 1000, "stops": [[0, "#ff0000"], [50, "#00ff00"], [100, "#0000ff"]]})
    );
    assert_eq!(
        ok(&s, json!({"duration": 100, "stops": [[33, "#123456"]]})),
        json!({"duration": 100, "stops": [[33, "#123456"]]}),
        "one stop, anywhere, at the shortest duration"
    );
}

#[test]
fn a_gradients_duration_is_an_integer_within_bounds() {
    let s = gradient();
    let with = |duration: Value| json!({"duration": duration, "stops": [[0, "#ff0000"]]});
    ok(&s, with(json!(30000)));
    assert!(bad(&s, with(json!(99))).contains("100"), "names the bound");
    assert!(bad(&s, with(json!(30001))).contains("30000"));
    for v in [json!(1000.5), json!("1000"), Value::Null] {
        bad(&s, with(v));
    }
    bad(&s, json!({"stops": [[0, "#ff0000"]]}));
}

#[test]
fn a_gradient_has_one_to_max_items_stops() {
    let s = gradient();
    assert!(bad(&s, json!({"duration": 1000, "stops": []})).contains('3'));
    let four = json!({"duration": 1000, "stops": [[0, "#000000"], [10, "#000000"], [20, "#000000"], [30, "#000000"]]});
    assert!(bad(&s, four).contains('3'), "names the most allowed");
    bad(&s, json!({"duration": 1000}));
    bad(&s, json!({"duration": 1000, "stops": "#ff0000"}));
}

#[test]
fn a_gradients_positions_run_from_0_to_100_strictly_increasing() {
    let s = gradient();
    let stops = |stops: Value| json!({"duration": 1000, "stops": stops});
    for v in [
        json!([[-1, "#000000"]]),
        json!([[101, "#000000"]]),
        json!([[33.5, "#000000"]]),
        json!([["0", "#000000"]]),
        json!([[50, "#000000"], [50, "#ffffff"]]),
        json!([[50, "#000000"], [20, "#ffffff"]]),
    ] {
        bad(&s, stops(v));
    }
}

#[test]
fn a_gradients_stops_are_position_colour_pairs() {
    let s = gradient();
    let stops = |stops: Value| json!({"duration": 1000, "stops": stops});
    for v in [
        json!([[0, "#fff"]]),
        json!([[0, "red"]]),
        json!([[0, null]]),
        json!([[0]]),
        json!([[0, "#000000", 1]]),
        json!([{"pos": 0, "color": "#000000"}]),
    ] {
        bad(&s, stops(v));
    }
}

#[test]
fn a_gradient_has_nothing_but_a_duration_and_stops() {
    let s = gradient();
    bad(
        &s,
        json!({"duration": 1000, "stops": [[0, "#000000"]], "repeat": true}),
    );
    bad(&s, json!([1000, [[0, "#000000"]]]));
}

/// A lighting zone, as Solaar's LED effects describe one: off, a steady
/// colour, or breathing with a colour, a period, a waveform and an intensity.
fn zone() -> SettingSpec {
    let ramp = vec![
        Choice(json!(0), "Default".into()),
        Choice(json!(1), "Yes".into()),
        Choice(json!(2), "No".into()),
    ];
    let form = vec![
        Choice(json!(0), "Default".into()),
        Choice(json!(1), "Sine".into()),
    ];
    spec(Kind::Effect).effects(vec![
        EffectSpec {
            value: json!(0),
            label: "Disabled".into(),
            params: vec![],
        },
        EffectSpec {
            value: json!(1),
            label: "Static".into(),
            params: vec![
                ParamSpec::color("color", "Color"),
                ParamSpec::choice("ramp", "Ramp", ramp),
            ],
        },
        EffectSpec {
            value: json!(10),
            label: "Breathe".into(),
            params: vec![
                ParamSpec::color("color", "Color"),
                ParamSpec::range("period", "Period", 1000, 20000).default_value(json!(5000)),
                ParamSpec::choice("form", "Waveform", form),
                ParamSpec::range("intensity", "Intensity", 0, 100).default_value(json!(100)),
            ],
        },
    ])
}

#[test]
fn an_effect_takes_one_of_its_effects_with_exactly_its_parameters() {
    let s = zone();
    assert_eq!(ok(&s, json!({"effect": 0})), json!({"effect": 0}));
    assert_eq!(
        ok(&s, json!({"effect": 1, "color": "#ff0000", "ramp": 0})),
        json!({"effect": 1, "color": "#ff0000", "ramp": 0})
    );
    let breathe =
        json!({"effect": 10, "color": "#00ff00", "period": 3000, "form": 1, "intensity": 80});
    assert_eq!(ok(&s, breathe.clone()), breathe);

    let reason = bad(&s, json!({"effect": 5}));
    assert!(reason.contains("Breathe"), "lists the effects: {reason}");
    let reason = bad(&s, json!({"effect": 1, "color": "#ff0000"}));
    assert!(reason.contains("ramp"), "names what's missing: {reason}");
    let reason = bad(&s, json!({"effect": 0, "color": "#ff0000"}));
    assert!(reason.contains("color"), "names what's extra: {reason}");
    for v in [
        json!({"color": "#ff0000"}),
        json!(1),
        json!("static"),
        Value::Null,
    ] {
        bad(&s, v);
    }
}

#[test]
fn an_effects_colour_is_rrggbb_and_is_lowercased() {
    let s = zone();
    assert_eq!(
        ok(&s, json!({"effect": 1, "color": "#FFaa00", "ramp": 2})),
        json!({"effect": 1, "color": "#ffaa00", "ramp": 2})
    );
    for colour in [json!("red"), json!("#fff"), json!(0xff0000), Value::Null] {
        bad(&s, json!({"effect": 1, "color": colour, "ramp": 0}));
    }
}

#[test]
fn an_effects_range_parameter_is_an_integer_within_bounds() {
    let s = zone();
    let breathe = |period: Value, intensity: Value| json!({"effect": 10, "color": "#000000", "period": period, "form": 0, "intensity": intensity});
    ok(&s, breathe(json!(1000), json!(0)));
    ok(&s, breathe(json!(20000), json!(100)));
    let reason = bad(&s, breathe(json!(999), json!(50)));
    assert!(reason.contains("Period"), "names the parameter: {reason}");
    bad(&s, breathe(json!(20001), json!(50)));
    bad(&s, breathe(json!(5000), json!(101)));
    bad(&s, breathe(json!("5000"), json!(50)));
    bad(&s, breathe(json!(5000.5), json!(50)));
}

#[test]
fn an_effects_choice_parameter_is_one_of_its_choices() {
    let s = zone();
    ok(&s, json!({"effect": 1, "color": "#000000", "ramp": 1}));
    let reason = bad(&s, json!({"effect": 1, "color": "#000000", "ramp": 3}));
    assert!(reason.contains("Ramp"), "names the parameter: {reason}");
    bad(&s, json!({"effect": 1, "color": "#000000", "ramp": "Yes"}));
}
