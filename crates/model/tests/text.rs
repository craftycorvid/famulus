// SPDX-License-Identifier: GPL-3.0-or-later
//! A value as people read it: the short form `famulusctl` prints and parses,
//! which the window shows too.

use famulus_model::text::{choices_for, find_choice, find_effect, plain, value};
use famulus_model::{Choice, EffectSpec, Group, Kind, ParamSpec, SettingSpec};
use serde_json::{Value, json};

fn hz(values: &[i64]) -> Vec<Choice> {
    values
        .iter()
        .map(|v| Choice(json!(v), format!("{v} Hz")))
        .collect()
}

fn rate() -> SettingSpec {
    SettingSpec::new("rate", "Report rate", Kind::Choice, Group::Performance)
        .choices(hz(&[125, 500, 1000]))
}

fn dpi() -> SettingSpec {
    let steps: Vec<Choice> = [400, 800, 1600]
        .iter()
        .map(|v| Choice(json!(v), v.to_string()))
        .collect();
    SettingSpec::new("dpi", "DPI", Kind::ChoiceMap, Group::Performance)
        .keys(vec![(json!("X"), "X".into()), (json!("Y"), "Y".into())])
        .choices(steps)
}

fn zone() -> SettingSpec {
    SettingSpec::new("zone", "Logo", Kind::Effect, Group::Lighting).effects(vec![
        EffectSpec {
            value: json!(0),
            label: "Disabled".into(),
            params: vec![],
        },
        EffectSpec {
            value: json!(1),
            label: "Static".into(),
            params: vec![ParamSpec::color("color", "Colour")],
        },
        EffectSpec {
            value: json!(2),
            label: "Breathe".into(),
            params: vec![
                ParamSpec::color("color", "Colour"),
                ParamSpec::range("period", "Period", 100, 5000),
                ParamSpec::choice(
                    "form",
                    "Form",
                    vec![
                        Choice(json!(0), "Default".into()),
                        Choice(json!(1), "Sine".into()),
                    ],
                ),
            ],
        },
    ])
}

#[test]
fn every_kind_prints_its_short_form() {
    let toggle = SettingSpec::new("t", "T", Kind::Toggle, Group::Other);
    assert_eq!(value(&toggle, &json!(true)), "on");
    assert_eq!(value(&toggle, &json!(false)), "off");
    assert_eq!(value(&rate(), &json!(500)), "500 Hz");
    let range = SettingSpec::new("r", "R", Kind::Range, Group::Power).unit(" min");
    assert_eq!(
        value(&range, &json!(5)),
        "5",
        "the unit is the caller's to add"
    );
    let eq = SettingSpec::new("eq", "EQ", Kind::MultiRange, Group::Audio);
    assert_eq!(
        value(&eq, &json!([["bass", 2], ["treble", -1]])),
        "bass=2,treble=-1"
    );
    assert_eq!(
        value(&dpi(), &json!([["X", 800], ["Y", 1600]])),
        "X=800,Y=1600"
    );
    let presets = SettingSpec::new("p", "P", Kind::DpiPresets, Group::Performance);
    assert_eq!(value(&presets, &json!([400, 800, 1600])), "400,800,1600");
    let color = SettingSpec::new("c", "C", Kind::Color, Group::Lighting);
    assert_eq!(value(&color, &json!("#ff0000")), "#ff0000");
    let gradient = SettingSpec::new("g", "G", Kind::Gradient, Group::Lighting);
    assert_eq!(
        value(
            &gradient,
            &json!({"duration": 1000, "stops": [[0, "#ff0000"], [100, "#0000ff"]]})
        ),
        "1000ms 0%:#ff0000,100%:#0000ff"
    );
    let text = SettingSpec::new("n", "Name", Kind::Text, Group::Other);
    assert_eq!(value(&text, &json!("desk")), "desk");
}

#[test]
fn effects_print_by_label_with_their_parameters() {
    assert_eq!(value(&zone(), &json!({"effect": 0})), "Disabled");
    assert_eq!(
        value(
            &zone(),
            &json!({"effect": 2, "color": "#00ff00", "period": 1000, "form": 1})
        ),
        "Breathe color=#00ff00,period=1000,form=Sine"
    );
    assert_eq!(
        value(&zone(), &json!({"effect": 9})),
        r#"{"effect":9}"#,
        "an effect the spec doesn't list prints as JSON"
    );
}

#[test]
fn a_missing_value_prints_as_none_unless_it_can_mean_off() {
    let color = SettingSpec::new("c", "C", Kind::Color, Group::Lighting);
    assert_eq!(value(&color, &Value::Null), "none");
    assert_eq!(value(&color.allow_off(), &Value::Null), "off");
    assert_eq!(value(&rate(), &Value::Null), "none");
}

#[test]
fn a_label_that_reads_as_another_value_prints_as_its_value() {
    let tricky = SettingSpec::new("t", "T", Kind::Choice, Group::Other).choices(vec![
        Choice(json!(1), "2".into()),
        Choice(json!(2), "two".into()),
    ]);
    assert_eq!(value(&tricky, &json!(1)), "1");
    assert_eq!(value(&tricky, &json!(2)), "two");
}

#[test]
fn a_key_without_choices_of_its_own_takes_the_shared_ones() {
    let spec = dpi().key_choices(vec![(json!("Y"), hz(&[125]))]);
    assert_eq!(choices_for(&spec, &json!("X")).len(), 3);
    assert_eq!(choices_for(&spec, &json!("Y")), hz(&[125]).as_slice());
}

#[test]
fn choices_and_effects_are_found_by_value_then_by_label_in_any_case() {
    let choices = hz(&[125, 500]);
    assert_eq!(find_choice(&choices, "500"), Some(&json!(500)));
    assert_eq!(find_choice(&choices, "125 HZ"), Some(&json!(125)));
    assert_eq!(find_choice(&choices, "250"), None);
    assert_eq!(
        find_effect(&zone(), "2").map(|e| e.label.as_str()),
        Some("Breathe")
    );
    assert_eq!(
        find_effect(&zone(), "static").map(|e| &e.value),
        Some(&json!(1))
    );
}

#[test]
fn plain_drops_a_strings_quotes() {
    assert_eq!(plain(&json!("X")), "X");
    assert_eq!(plain(&json!(12)), "12");
    assert_eq!(plain(&json!(true)), "true");
}

#[test]
fn groups_come_in_display_order_with_their_labels() {
    let labels: Vec<&str> = Group::ALL.iter().map(|g| g.label()).collect();
    assert_eq!(
        labels,
        [
            "Performance",
            "Audio",
            "Lighting",
            "Power",
            "Buttons & Scrolling",
            "Other"
        ]
    );
}
