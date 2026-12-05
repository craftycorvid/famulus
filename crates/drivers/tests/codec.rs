// SPDX-License-Identifier: GPL-3.0-or-later
//! What the golden vectors can't show: values rivalcfg refuses, refused by
//! the codecs before anything is sent, and the report framing.

use famulus_devicedb::{Connection, SettingDef, families};
use famulus_drivers::DriverError;
use famulus_drivers::steelseries::codec;
use famulus_hid::ReportType;
use serde_json::{Value, json};

fn setting(file: &str, id: &str) -> &'static SettingDef {
    families()
        .iter()
        .find(|f| f.file == file)
        .and_then(|f| f.settings.iter().find(|s| s.id == id))
        .unwrap_or_else(|| panic!("{file} has no {id}"))
}

fn refusal(def: &SettingDef, value: Value) -> String {
    match codec::encode(def, Connection::Wired, &value) {
        Err(DriverError::Invalid(why)) => why,
        other => panic!("{value} should be refused as invalid, not {other:?}"),
    }
}

/// The Rival 700's logo: an rgbgradientv2.
fn v2() -> &'static SettingDef {
    setting("steelseries/rival700.toml", "logo_color")
}

#[test]
fn an_rgbgradientv2_too_short_for_its_stops_is_refused() {
    // Three stops, and a fourth rivalcfg adds at 100% to close the loop:
    // at least 133 ms.
    let value =
        json!({"duration": 132, "stops": [[0, "#ff0000"], [33, "#00ff00"], [66, "#0000ff"]]});
    let why = refusal(v2(), value);
    assert!(why.contains("133"), "{why}");
    let enough =
        json!({"duration": 133, "stops": [[0, "#ff0000"], [33, "#00ff00"], [66, "#0000ff"]]});
    assert!(codec::encode(v2(), Connection::Wired, &enough).is_ok());
}

#[test]
fn an_rgbgradientv2_with_a_stop_too_close_for_its_duration_is_refused() {
    // 99 ms over three stops is long enough, but 1% of it rounds to 0 ms.
    let value = json!({"duration": 99, "stops": [[0, "#ff0000"], [1, "#00ff00"]]});
    let why = refusal(v2(), value);
    assert!(why.contains("0 ms"), "{why}");
}

#[test]
fn an_rgbgradientv2_longer_than_30_seconds_is_refused() {
    let value = json!({"duration": 30001, "stops": [[0, "#ff0000"]]});
    refusal(v2(), value);
}

#[test]
fn values_that_dont_fit_are_refused_not_sent() {
    let rate = setting("steelseries/aerox9_wireless.toml", "polling_rate");
    refusal(rate, json!(300));
    refusal(rate, json!("fast"));
    let color = setting("steelseries/aerox9_wireless.toml", "z1_color");
    refusal(color, json!("red"));
    refusal(color, Value::Null);
    let buttons = setting("steelseries/prime.toml", "buttons_mapping");
    refusal(buttons, json!([["button1", "nothing"]]));
}

#[test]
fn a_report_is_id_zero_command_value_suffix_and_padding() {
    // The Prime's colour has a suffix; the Rival 110's has a packet length.
    let prime = setting("steelseries/prime.toml", "color");
    let (report, bytes) = codec::encode(prime, Connection::Wired, &json!("#010203")).unwrap();
    assert_eq!(report, ReportType::Output);
    assert_eq!(bytes[0], 0, "report id 0");
    assert_eq!(
        &bytes[1..1 + prime.command(Connection::Wired).len()],
        prime.command(Connection::Wired)
    );
    assert!(bytes.ends_with(prime.suffix));
    let rival = setting("steelseries/rival110.toml", "color");
    let (_, bytes) = codec::encode(rival, Connection::Wired, &json!("#010203")).unwrap();
    assert_eq!(bytes.len(), 1 + rival.packet_length);
}

#[test]
fn commands_follow_the_connection() {
    let rate = setting("steelseries/aerox9_wireless.toml", "polling_rate");
    let (_, wired) = codec::encode(rate, Connection::Wired, &json!(1000)).unwrap();
    let (_, wireless) = codec::encode(rate, Connection::Wireless, &json!(1000)).unwrap();
    assert_eq!(wired, [0x00, 0x2B, 0x00]);
    assert_eq!(wireless, [0x00, 0x6B, 0x00]);
}

#[test]
fn feature_reports_are_feature_reports() {
    let (report, _) = codec::encode(v2(), Connection::Wired, &json!("#ff0000")).unwrap();
    assert_eq!(report, ReportType::Feature);
}
