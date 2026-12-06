// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use famulus_model::{Choice, EffectSpec, Group, Kind, ParamSpec};
use serde_json::json;

fn t(text: &str) -> Input {
    Input::Text(text.into())
}

fn hz(values: &[i64]) -> Vec<Choice> {
    values
        .iter()
        .map(|v| Choice(json!(v), format!("{v} Hz")))
        .collect()
}

fn toggle() -> SettingSpec {
    SettingSpec::new("hires", "High resolution", Kind::Toggle, Group::Input)
}

fn rate() -> SettingSpec {
    SettingSpec::new(
        "report_rate",
        "Report rate",
        Kind::Choice,
        Group::Performance,
    )
    .choices(hz(&[125, 250, 500, 1000]))
}

fn profiles() -> SettingSpec {
    SettingSpec::new(
        "onboard_profiles",
        "Onboard profiles",
        Kind::Choice,
        Group::Performance,
    )
    .choices(vec![
        Choice(json!(0), "Disabled".into()),
        Choice(json!(1), "Profile 1".into()),
    ])
}

fn timer() -> SettingSpec {
    SettingSpec::new("auto_off", "Inactive time", Kind::Range, Group::Power)
        .range(0, 90, 5)
        .unit(" min")
}

fn equalizer() -> SettingSpec {
    SettingSpec::new("equalizer", "Equalizer", Kind::MultiRange, Group::Audio)
        .range(-12, 12, 1)
        .keys(vec![
            (json!(0), "32".into()),
            (json!(1), "64".into()),
            (json!(2), "125".into()),
        ])
}

fn dpi() -> SettingSpec {
    let choices: Vec<Choice> = [400, 800, 1600]
        .iter()
        .map(|v| Choice(json!(v), v.to_string()))
        .collect();
    SettingSpec::new(
        "dpi_extended",
        "Sensitivity",
        Kind::ChoiceMap,
        Group::Performance,
    )
    .keys(vec![
        (json!("X"), "Horizontal".into()),
        (json!("Y"), "Vertical".into()),
    ])
    .key_choices(vec![(json!("X"), choices.clone()), (json!("Y"), choices)])
}

fn presets() -> SettingSpec {
    SettingSpec::new(
        "sensitivity",
        "Presets",
        Kind::DpiPresets,
        Group::Performance,
    )
    .range(100, 18000, 100)
    .max_items(5)
}

fn color() -> SettingSpec {
    SettingSpec::new("color", "Logo color", Kind::Color, Group::Lighting)
}

fn reactive() -> SettingSpec {
    color().allow_off()
}

fn rainbow() -> SettingSpec {
    SettingSpec::new("rainbow", "Rainbow", Kind::Action, Group::Lighting)
}

fn name() -> SettingSpec {
    SettingSpec::new("name", "Name", Kind::Text, Group::Other)
}

fn gradient() -> SettingSpec {
    SettingSpec::new("logo_color", "Logo color", Kind::Gradient, Group::Lighting)
        .range(0, 30000, 1)
        .max_items(14)
}

/// A SteelSeries button map, with choices a short form could trip on.
fn buttons() -> SettingSpec {
    let choices = vec![
        Choice(json!("button1"), "Button 1".into()),
        Choice(json!("button6"), "Button 6".into()),
        Choice(json!("dpi"), "DPI switch".into()),
        Choice(json!("pageup"), "PageUp".into()),
        Choice(json!(","), ",".into()),
        Choice(json!("keypad,"), "Keypad,".into()),
        Choice(json!("="), "=".into()),
    ];
    SettingSpec::new(
        "buttons_mapping",
        "Buttons mapping",
        Kind::ChoiceMap,
        Group::Input,
    )
    .keys(vec![
        (json!("button1"), "Button 1".into()),
        (json!("button6"), "Button 6".into()),
    ])
    .key_choices(vec![
        (json!("button1"), choices.clone()),
        (json!("button6"), choices),
    ])
    .default_value(json!([["button1", "button1"], ["button6", "dpi"]]))
}

/// A Logitech lighting zone: off, a steady colour, or breathing.
fn zone() -> SettingSpec {
    let ramp = vec![
        Choice(json!(0), "Default".into()),
        Choice(json!(1), "Yes".into()),
        Choice(json!(2), "No".into()),
    ];
    let form = vec![
        Choice(json!(0), "Default".into()),
        Choice(json!(1), "Sine".into()),
        Choice(json!(2), "Square".into()),
    ];
    SettingSpec::new("led_zone_1", "LEDs Primary", Kind::Effect, Group::Lighting).effects(vec![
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

/// Logitech's gestures: each one on or off.
fn gestures() -> SettingSpec {
    let on_off = vec![
        Choice(json!(true), "On".into()),
        Choice(json!(false), "Off".into()),
    ];
    SettingSpec::new(
        "gesture2-gestures",
        "Gestures",
        Kind::ChoiceMap,
        Group::Input,
    )
    .keys(vec![
        (json!(1), "Single tap".into()),
        (json!(4), "Scroll with two fingers".into()),
    ])
    .choices(on_off)
}

/// Logitech's key remapping: every key shares one list of actions.
fn remap() -> SettingSpec {
    SettingSpec::new(
        "persistent-remappable-keys",
        "Persistent key/button mapping",
        Kind::ChoiceMap,
        Group::Input,
    )
    .keys(vec![
        (json!(83), "Back Button".into()),
        (json!(86), "Forward Button".into()),
    ])
    .choices(vec![
        Choice(json!(56), "Left Click".into()),
        Choice(json!(58), "Mouse Back Button".into()),
        Choice(json!(59), "Mouse Forward Button".into()),
    ])
}

fn ok(spec: &SettingSpec, text: &str) -> Value {
    parse(spec, &t(text), None).unwrap_or_else(|e| panic!("{text:?}: {e}"))
}

fn err(spec: &SettingSpec, input: &Input, current: Option<&Value>) -> String {
    parse(spec, input, current).expect_err(&format!("{input:?} should be refused"))
}

#[test]
fn toggles_take_on_off_true_false_1_and_0() {
    for (text, value) in [
        ("on", true),
        ("off", false),
        ("true", true),
        ("false", false),
        ("1", true),
        ("0", false),
        ("ON", true),
        ("Off", false),
    ] {
        assert_eq!(ok(&toggle(), text), json!(value), "{text}");
    }
    err(&toggle(), &t("maybe"), None);
}

#[test]
fn choices_take_a_value_or_a_label_in_any_case() {
    assert_eq!(ok(&rate(), "500"), json!(500));
    assert_eq!(ok(&rate(), "250 hz"), json!(250));
    assert_eq!(ok(&profiles(), "Profile 1"), json!(1));
    assert_eq!(ok(&profiles(), "disabled"), json!(0));
    assert_eq!(ok(&profiles(), "1"), json!(1));
    let why = err(&rate(), &t("300"), None);
    assert!(why.contains("125 Hz"), "names the choices: {why}");
}

#[test]
fn ranges_take_an_integer_on_the_step() {
    assert_eq!(ok(&timer(), "45"), json!(45));
    assert_eq!(
        ok(&equalizer(), "0=-12,1=0,2=12"),
        json!([[0, -12], [1, 0], [2, 12]])
    );
    for bad in ["46", "95", "-5", "ten", "4.5", ""] {
        err(&timer(), &t(bad), None);
    }
}

#[test]
fn keys_left_out_keep_their_current_value() {
    let eq = json!([[0, 1], [1, 2], [2, 3]]);
    assert_eq!(
        parse(&equalizer(), &t("1=5"), Some(&eq)),
        Ok(json!([[0, 1], [1, 5], [2, 3]]))
    );
    let xy = json!([["X", 800], ["Y", 800]]);
    assert_eq!(
        parse(&dpi(), &t("X=1600"), Some(&xy)),
        Ok(json!([["X", 1600], ["Y", 800]]))
    );
}

#[test]
fn keys_are_matched_by_key_then_by_label() {
    let eq = json!([[0, 0], [1, 0], [2, 0]]);
    assert_eq!(
        parse(&equalizer(), &t("64=4"), Some(&eq)),
        Ok(json!([[0, 0], [1, 4], [2, 0]])),
        "64 is band 1's label"
    );
    assert_eq!(
        parse(&equalizer(), &t("2=4"), Some(&eq)),
        Ok(json!([[0, 0], [1, 0], [2, 4]])),
        "2 is a key"
    );
    let xy = json!([["X", 800], ["Y", 800]]);
    assert_eq!(
        parse(&dpi(), &t("vertical=400"), Some(&xy)),
        Ok(json!([["X", 800], ["Y", 400]]))
    );
}

#[test]
fn without_a_current_value_every_key_is_needed() {
    for current in [None, Some(&Value::Null)] {
        let why = err(&equalizer(), &t("0=1"), current);
        assert!(
            why.contains('1') && why.contains('2'),
            "names the missing keys: {why}"
        );
    }
    assert_eq!(
        ok(&equalizer(), "2=3,0=1,1=2"),
        json!([[0, 1], [1, 2], [2, 3]])
    );
}

#[test]
fn bad_maps_are_refused() {
    let eq = json!([[0, 0], [1, 0], [2, 0]]);
    let xy = json!([["X", 800], ["Y", 800]]);
    for bad in ["9=1", "0=1,0=2", "0", "0=", "=1", "0=13", "0=x", "0=1,"] {
        err(&equalizer(), &t(bad), Some(&eq));
    }
    err(&dpi(), &t("X=123"), Some(&xy));
}

#[test]
fn a_map_merges_over_the_default_when_nothing_is_written() {
    let expected = json!([["button1", "button1"], ["button6", "pageup"]]);
    for current in [None, Some(&Value::Null)] {
        assert_eq!(
            parse(&buttons(), &t("button6=pageup"), current),
            Ok(expected.clone())
        );
    }
    let written = json!([["button1", "pageup"], ["button6", "button6"]]);
    assert_eq!(
        parse(&buttons(), &t("button6=dpi"), Some(&written)),
        Ok(json!([["button1", "pageup"], ["button6", "dpi"]])),
        "what was written comes before the default"
    );
}

#[test]
fn buttons_are_matched_by_value_then_by_label() {
    assert_eq!(
        parse(&buttons(), &t("Button 6=PageUp,button1=DPI switch"), None),
        Ok(json!([["button1", "dpi"], ["button6", "pageup"]]))
    );
}

#[test]
fn choices_with_commas_and_equals_signs_read_back() {
    let commas = json!([["button1", ","], ["button6", "keypad,"]]);
    assert_eq!(text(&buttons(), &commas), "button1=,,button6=keypad,");
    assert_eq!(
        parse(&buttons(), &t("button1=,,button6=keypad,"), None),
        Ok(commas)
    );
    let equals = json!([["button1", "="], ["button6", "dpi"]]);
    assert_eq!(text(&buttons(), &equals), "button1==,button6=dpi");
    assert_eq!(parse(&buttons(), &t("button1=="), None), Ok(equals));
}

#[test]
fn gradients_take_a_colour_or_a_duration_and_stops() {
    assert_eq!(ok(&gradient(), "#FF8000"), json!("#ff8000"));
    let three = json!({
        "duration": 1000,
        "stops": [[0, "#ff0000"], [33, "#00ff00"], [66, "#0000ff"]]
    });
    assert_eq!(
        ok(&gradient(), "1000ms 0%:#ff0000,33%:#00ff00,66%:#0000ff"),
        three
    );
    assert_eq!(
        ok(&gradient(), " 1000ms  0%:#FF0000, 33%:#00ff00 ,66:#0000ff "),
        three,
        "spaces, capitals, and rivalcfg's position without %"
    );
    for bad in [
        "red",
        "1000 0%:#ff0000",
        "1000ms",
        "ms 0%:#ff0000",
        "1000ms 0%:red",
        "1000ms 0%#ff0000",
        "1000ms x%:#ff0000",
        "1000ms 50%:#ff0000,10%:#00ff00",
        "40000ms 0%:#ff0000",
    ] {
        err(&gradient(), &t(bad), None);
    }
}

#[test]
fn presets_are_a_comma_separated_list() {
    assert_eq!(ok(&presets(), "400,800,1600"), json!([400, 800, 1600]));
    assert_eq!(ok(&presets(), "400, 800"), json!([400, 800]));
    for bad in ["", "400,abc", "450", "100,200,300,400,500,600", "400,,800"] {
        err(&presets(), &t(bad), None);
    }
}

#[test]
fn colors_are_hex_or_off_where_off_is_allowed() {
    assert_eq!(ok(&color(), "#FF8000"), json!("#ff8000"));
    assert_eq!(ok(&reactive(), "off"), Value::Null);
    assert_eq!(ok(&reactive(), "OFF"), Value::Null);
    for bad in ["off", "red", "#ff80", "ff8000"] {
        err(&color(), &t(bad), None);
    }
}

#[test]
fn actions_take_no_value_and_everything_else_needs_one() {
    assert_eq!(parse(&rainbow(), &Input::Nothing, None), Ok(Value::Null));
    err(&rainbow(), &t("now"), None);
    for spec in [
        toggle(),
        rate(),
        timer(),
        equalizer(),
        dpi(),
        presets(),
        color(),
        name(),
    ] {
        let why = err(&spec, &Input::Nothing, None);
        assert!(why.contains("value"), "{}: {why}", spec.id);
    }
}

#[test]
fn text_is_taken_as_it_is() {
    assert_eq!(
        ok(&name(), "My mouse, the good one"),
        json!("My mouse, the good one")
    );
}

#[test]
fn json_works_for_every_kind_and_is_validated() {
    let json = |spec: &SettingSpec, text: &str| parse(spec, &Input::Json(text.into()), None);
    assert_eq!(json(&toggle(), "true"), Ok(json!(true)));
    assert_eq!(json(&rate(), "500"), Ok(json!(500)));
    assert_eq!(json(&timer(), "45"), Ok(json!(45)));
    assert_eq!(
        json(&dpi(), r#"[["Y", 400], ["X", 1600]]"#),
        Ok(json!([["X", 1600], ["Y", 400]]))
    );
    assert_eq!(json(&presets(), "[400, 800]"), Ok(json!([400, 800])));
    assert_eq!(json(&reactive(), "null"), Ok(Value::Null));
    assert_eq!(json(&rainbow(), "null"), Ok(Value::Null));
    assert_eq!(json(&name(), r#""hi""#), Ok(json!("hi")));
    assert!(json(&timer(), "{oops").is_err(), "not JSON");
    assert!(json(&timer(), "46").is_err(), "off the step");
    assert!(
        json(&dpi(), r#"[["X", 400]]"#).is_err(),
        "--json is the whole value: nothing is merged"
    );
}

#[test]
fn values_print_in_the_form_they_are_parsed_from() {
    let cases = [
        (toggle(), json!(true), "on"),
        (toggle(), json!(false), "off"),
        (rate(), json!(1000), "1000 Hz"),
        (profiles(), json!(1), "Profile 1"),
        (timer(), json!(30), "30"),
        (
            equalizer(),
            json!([[0, 1], [1, -5], [2, 3]]),
            "0=1,1=-5,2=3",
        ),
        (dpi(), json!([["X", 1600], ["Y", 800]]), "X=1600,Y=800"),
        (presets(), json!([400, 800]), "400,800"),
        (color(), json!("#ff8000"), "#ff8000"),
        (reactive(), Value::Null, "off"),
        (name(), json!("Mouse"), "Mouse"),
        (gradient(), json!("#ff8000"), "#ff8000"),
        (
            gradient(),
            json!({"duration": 1000, "stops": [[0, "#ff0000"], [50, "#0000ff"]]}),
            "1000ms 0%:#ff0000,50%:#0000ff",
        ),
        (
            buttons(),
            json!([["button1", "pageup"], ["button6", "dpi"]]),
            "button1=pageup,button6=dpi",
        ),
        (zone(), json!({"effect": 0}), "Disabled"),
        (
            zone(),
            json!({"effect": 1, "color": "#ff0000", "ramp": 2}),
            "Static color=#ff0000,ramp=No",
        ),
        (
            zone(),
            json!({"effect": 10, "color": "#00ff00", "period": 3000, "form": 1, "intensity": 80}),
            "Breathe color=#00ff00,period=3000,form=Sine,intensity=80",
        ),
        (
            remap(),
            json!([[83, 59], [86, 56]]),
            "83=Mouse Forward Button,86=Left Click",
        ),
    ];
    for (spec, value, printed) in cases {
        assert_eq!(text(&spec, &value), printed, "{}", spec.id);
        assert_eq!(
            parse(&spec, &t(printed), Some(&value)),
            Ok(value),
            "{} reads back",
            spec.id
        );
    }
}

#[test]
fn effects_take_an_effect_by_value_or_label_and_its_parameters() {
    assert_eq!(ok(&zone(), "disabled"), json!({"effect": 0}));
    assert_eq!(ok(&zone(), "0"), json!({"effect": 0}));
    assert_eq!(
        ok(&zone(), "Static color=#FF0000,ramp=yes"),
        json!({"effect": 1, "color": "#ff0000", "ramp": 1})
    );
    // Parameters by key or label, choices by value or label.
    assert_eq!(
        ok(
            &zone(),
            "10 Color=#00ff00, period=3000, Waveform=2, intensity=80"
        ),
        json!({"effect": 10, "color": "#00ff00", "period": 3000, "form": 2, "intensity": 80})
    );
    let unknown = err(&zone(), &t("sparkle"), None);
    assert!(unknown.contains("Breathe"), "lists the effects: {unknown}");
    let wrong = err(&zone(), &t("static color=#ff0000,speed=3"), None);
    assert!(wrong.contains("speed"), "{wrong}");
    let bad = err(&zone(), &t("static color=#ff0000,ramp=sometimes"), None);
    assert!(bad.contains("sometimes"), "{bad}");
}

#[test]
fn parameters_left_out_keep_the_current_value_for_the_same_effect() {
    let current =
        json!({"effect": 10, "color": "#00ff00", "period": 3000, "form": 1, "intensity": 80});
    assert_eq!(
        parse(&zone(), &t("breathe color=#0000ff"), Some(&current)),
        Ok(json!({"effect": 10, "color": "#0000ff", "period": 3000, "form": 1, "intensity": 80}))
    );
}

#[test]
fn parameters_left_out_take_their_default_when_the_effect_changes_or_are_named() {
    let current = json!({"effect": 1, "color": "#ff0000", "ramp": 0});
    assert_eq!(
        parse(
            &zone(),
            &t("breathe color=#0000ff,form=sine"),
            Some(&current)
        ),
        Ok(json!({"effect": 10, "color": "#0000ff", "period": 5000, "form": 1, "intensity": 100}))
    );
    // Static's colour and ramp have no default, and Breathe's colour none.
    let missing = err(&zone(), &t("breathe form=sine"), Some(&current));
    assert!(missing.contains("color"), "{missing}");
    let missing = err(&zone(), &t("static"), None);
    assert!(
        missing.contains("color") && missing.contains("ramp"),
        "{missing}"
    );
}

#[test]
fn on_off_maps_take_on_and_off() {
    assert_eq!(
        ok(&gestures(), "Single tap=on,4=off"),
        json!([[1, true], [4, false]])
    );
    let current = json!([[1, true], [4, true]]);
    assert_eq!(
        parse(&gestures(), &t("4=Off"), Some(&current)),
        Ok(json!([[1, true], [4, false]]))
    );
    assert_eq!(
        text(&gestures(), &json!([[1, true], [4, false]])),
        "1=On,4=Off"
    );
}

#[test]
fn a_key_without_choices_of_its_own_takes_the_shared_ones() {
    assert_eq!(
        ok(&remap(), "Back Button=Mouse Forward Button,86=58"),
        json!([[83, 59], [86, 58]])
    );
    let bad = err(&remap(), &t("83=Right Click,86=58"), None);
    assert!(bad.contains("Right Click"), "{bad}");
}

#[test]
fn a_label_that_reads_as_another_value_prints_as_its_value() {
    let tricky = SettingSpec::new("t", "Tricky", Kind::Choice, Group::Other).choices(vec![
        Choice(json!(1), "2".into()),
        Choice(json!(2), "1".into()),
    ]);
    assert_eq!(text(&tricky, &json!(1)), "1");
    assert_eq!(parse(&tricky, &t("1"), None), Ok(json!(1)));
}

#[test]
fn a_missing_value_prints_as_none_unless_it_can_mean_off() {
    assert_eq!(text(&color(), &Value::Null), "none", "never written");
    assert_eq!(text(&reactive(), &Value::Null), "off");
    assert_eq!(text(&presets(), &Value::Null), "none");
}
