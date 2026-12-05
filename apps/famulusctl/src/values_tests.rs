// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use famulus_model::{Choice, Group, Kind};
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
