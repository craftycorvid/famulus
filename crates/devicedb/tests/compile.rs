// SPDX-License-Identifier: GPL-3.0-or-later
//! The definition compiler, given definitions as strings: the hand-written
//! fixture compiles, and each kind of broken definition is refused with a
//! message that names its file.

#[path = "../build/compile.rs"]
#[allow(dead_code)]
mod compile;

const GOOD: &str = include_str!("fixtures/devices/fixture.toml");

fn compile_files(files: &[(&str, &str)]) -> Result<String, String> {
    let files: Vec<(String, String)> = files
        .iter()
        .map(|(name, text)| (name.to_string(), text.to_string()))
        .collect();
    compile::compile(&files)
}

/// The fixture, with the first `old` replaced by `new`.
fn broken(old: &str, new: &str) -> String {
    assert!(GOOD.contains(old), "the fixture has no {old:?}");
    GOOD.replacen(old, new, 1)
}

/// The compiler's complaint about `text`, as the file `steelseries/broken.toml`.
fn refusal(text: &str) -> String {
    let error = compile_files(&[("steelseries/broken.toml", text)])
        .expect_err("the definition should be refused");
    assert!(
        error.starts_with("steelseries/broken.toml: "),
        "the message names the file: {error}"
    );
    error
}

fn assert_mentions(error: &str, words: &[&str]) {
    for word in words {
        assert!(error.contains(word), "{word:?} isn't in: {error}");
    }
}

#[test]
fn the_fixture_compiles() {
    let tables = compile_files(&[("fixture.toml", GOOD)]).unwrap();
    assert!(tables.contains("fixture-mouse-plus"), "{tables}");
}

#[test]
fn nothing_compiles_to_no_families() {
    let tables = compile_files(&[]).unwrap();
    assert!(tables.contains("FAMILIES"), "{tables}");
}

#[test]
fn toml_that_doesnt_parse_is_refused() {
    let error = refusal(&broken("interface = 3", "interface = = 3"));
    assert_mentions(&error, &["interface"]);
}

// Unknown codecs and fields

#[test]
fn an_unknown_codec_is_refused() {
    let error = refusal(&broken(r#"name = "rgbcolor""#, r#"name = "rgbcolour""#));
    assert_mentions(&error, &["rgbcolour"]);
}

#[test]
fn an_unknown_battery_codec_is_refused() {
    let error = refusal(&broken("steelseries.battery_v1", "steelseries.battery_v9"));
    assert_mentions(&error, &["steelseries.battery_v9"]);
}

#[test]
fn an_unknown_setting_field_is_refused() {
    let error = refusal(&broken(
        r#"label = "Sleep timer""#,
        r#"lable = "Sleep timer""#,
    ));
    assert_mentions(&error, &["lable"]);
}

#[test]
fn an_unknown_codec_parameter_is_refused() {
    let error = refusal(&broken("field_length = 5", "field_length = 5, width = 2"));
    assert_mentions(&error, &["width"]);
}

#[test]
fn an_unknown_connection_field_is_refused() {
    let error = refusal(&broken("readback = 64", "readback = 64\ntimeout = 200"));
    assert_mentions(&error, &["timeout"]);
}

#[test]
fn an_unknown_connection_is_refused() {
    let error = refusal(&broken(
        r#"[connection."2.4 GHz"]"#,
        "[connection.bluetooth]",
    ));
    assert_mentions(&error, &["bluetooth"]);
}

// Duplicates

#[test]
fn a_model_key_in_two_files_is_refused_naming_both() {
    let other = GOOD
        .replace("1038:fff0", "1038:ffe0")
        .replace("1038:fff1", "1038:ffe1")
        .replace("1038:fff2", "1038:ffe2")
        .replace("1038:FFF3", "1038:ffe3");
    let error = compile_files(&[("a.toml", GOOD), ("b.toml", &other)]).unwrap_err();
    assert!(error.starts_with("b.toml: "), "{error}");
    assert_mentions(&error, &["fixture-mouse", "a.toml"]);
}

#[test]
fn a_usb_id_in_two_files_is_refused_naming_both() {
    let other = GOOD
        .replace("fixture-mouse", "other-mouse")
        .replace("1038:fff0", "1038:ffe0")
        .replace("1038:fff1", "1038:ffe1")
        .replace("1038:fff2", "1038:ffe2");
    let error = compile_files(&[("a.toml", GOOD), ("b.toml", &other)]).unwrap_err();
    assert!(error.starts_with("b.toml: "), "{error}");
    assert_mentions(&error, &["1038:fff3", "a.toml"]);
}

#[test]
fn a_usb_id_twice_in_one_file_is_refused() {
    let error = refusal(&broken(
        r#"["1038:fff2", "1038:FFF3"]"#,
        r#"["1038:fff2", "1038:FFF2"]"#,
    ));
    assert_mentions(&error, &["1038:fff2"]);
}

#[test]
fn a_model_key_twice_in_one_file_is_refused() {
    let error = refusal(&broken(
        r#"key = "fixture-mouse-plus""#,
        r#"key = "fixture-mouse""#,
    ));
    assert_mentions(&error, &["fixture-mouse"]);
}

#[test]
fn a_setting_id_twice_is_refused() {
    let error = refusal(&broken(r#"id = "lift_off""#, r#"id = "sleep_timer""#));
    assert_mentions(&error, &["sleep_timer"]);
}

// Connections differ only in their bytes

#[test]
fn connections_that_disagree_on_a_report_type_are_refused() {
    let error = refusal(&broken(
        "report = \"feature\"\ncommand",
        "report = { wired = \"output\", \"2.4 GHz\" = \"feature\" }\ncommand",
    ));
    assert_mentions(&error, &["default_lighting", "report", "only"]);
}

#[test]
fn connections_that_disagree_on_a_packet_length_are_refused() {
    let error = refusal(&broken(
        "packet_length = 64\nchoices",
        "packet_length = { wired = 64, \"2.4 GHz\" = 65 }\nchoices",
    ));
    assert_mentions(&error, &["default_lighting", "packet_length"]);
}

#[test]
fn connections_that_agree_may_say_so_separately() {
    let text = broken(
        "report = \"feature\"\ncommand",
        "report = { wired = \"feature\", \"2.4 GHz\" = \"feature\" }\ncommand",
    );
    compile_files(&[("agree.toml", &text)]).unwrap();
}

/// The fixture without its 2.4 GHz connection.
fn without_wireless() -> String {
    let start = GOOD.find("[connection.\"2.4 GHz\"]").unwrap();
    let end = start + GOOD[start..].find("\n\n").unwrap() + 2;
    format!("{}{}", &GOOD[..start], &GOOD[end..])
}

#[test]
fn a_model_on_a_connection_the_family_lacks_is_refused() {
    let error = refusal(&without_wireless());
    assert_mentions(&error, &["fixture-mouse", "2.4 GHz"]);
}

#[test]
fn a_command_for_a_connection_the_family_lacks_is_refused() {
    let text = without_wireless().replace(
        r#"usb = { wired = ["1038:fff0"], "2.4 GHz" = ["1038:fff1"] }"#,
        r#"usb = { wired = ["1038:fff0"] }"#,
    );
    let error = refusal(&text);
    assert_mentions(&error, &["polling_rate", "2.4 GHz"]);
}

#[test]
fn a_setting_without_a_command_for_every_connection_is_refused() {
    let error = refusal(&broken(
        r#"command = { wired = [0x29], "2.4 GHz" = [0x69] }"#,
        "command = { wired = [0x29] }",
    ));
    assert_mentions(&error, &["sleep_timer", "2.4 GHz"]);
}

// Values that don't fit their own setting

#[test]
fn a_default_outside_its_range_is_refused() {
    let error = refusal(&broken("default = 5", "default = 25"));
    assert_mentions(&error, &["sleep_timer", "default", "25"]);
}

#[test]
fn a_default_that_isnt_a_choice_is_refused() {
    let error = refusal(&broken("default = 1000", "default = 250"));
    assert_mentions(&error, &["polling_rate", "default", "250"]);
}

#[test]
fn a_button_default_that_isnt_a_choice_is_refused() {
    let error = refusal(&broken(r#"["button6", "dpi"]"#, r#"["button6", "sniper"]"#));
    assert_mentions(&error, &["buttons_mapping", "default", "sniper"]);
}

#[test]
fn a_gradient_default_with_stops_out_of_order_is_refused() {
    let error = refusal(&broken("[33, \"#ffea00\"]", "[70, \"#ffea00\"]"));
    assert_mentions(&error, &["logo_gradient", "default"]);
}

#[test]
fn off_is_a_default_only_for_a_colour_that_can_be_off() {
    let error = refusal(&broken(r##"default = "#FF0000""##, r#"default = "off""#));
    assert_mentions(&error, &["logo_color", "default"]);
}

// Codecs and the settings they serve

#[test]
fn a_codec_for_another_kind_is_refused() {
    let error = refusal(&broken(
        "kind = \"range\"\ngroup = \"power\"",
        "kind = \"choice\"\ngroup = \"power\"",
    ));
    assert_mentions(&error, &["sleep_timer", "range", "choice"]);
}

#[test]
fn a_choice_without_bytes_is_refused() {
    let error = refusal(&broken(
        r#"{ value = 125, label = "125 Hz", bytes = [0x03] }"#,
        r#"{ value = 125, label = "125 Hz" }"#,
    ));
    assert_mentions(&error, &["polling_rate", "125"]);
}

#[test]
fn a_range_codec_whose_output_doesnt_match_its_range_is_refused() {
    let error = refusal(&broken(
        "output = [0x000000, 0x124F80, 60000]",
        "output = [0, 10, 1]",
    ));
    assert_mentions(&error, &["sleep_timer", "output"]);
}

#[test]
fn a_dpi_table_that_doesnt_cover_its_range_is_refused() {
    let error = refusal(&broken(
        "output = [[400, 0x01], [800, 0x02], [1200, 0x03]]",
        "output = [[400, 0x01], [800, 0x02]]",
    ));
    assert_mentions(&error, &["lift_off", "output"]);
}

#[test]
fn a_button_without_an_offset_is_refused() {
    let error = refusal(&broken(
        r#"{ value = "button2", label = "Button 2", offset = 5 }"#,
        r#"{ value = "button2", label = "Button 2" }"#,
    ));
    assert_mentions(&error, &["buttons_mapping", "button2"]);
}

#[test]
fn a_button_choice_wider_than_its_field_is_refused() {
    let error = refusal(&broken(
        "bytes = [0x61, 0xE2]",
        "bytes = [0x61, 0xE2, 0, 0, 0, 0]",
    ));
    assert_mentions(&error, &["buttons_mapping", "mute"]);
}

#[test]
fn a_gradient_header_field_outside_the_header_is_refused() {
    let error = refusal(&broken(
        "color_count_offset = 25",
        "color_count_offset = 26",
    ));
    assert_mentions(&error, &["logo_gradient", "color_count_offset"]);
}

#[test]
fn a_family_without_models_is_refused() {
    let text = GOOD
        .split("[connection.wired]")
        .nth(1)
        .map(|rest| format!("sources = []\n\n[connection.wired]{rest}"))
        .unwrap();
    let error = refusal(&text);
    assert_mentions(&error, &["model"]);
}

#[test]
fn a_bad_usb_id_is_refused() {
    let error = refusal(&broken("1038:fff0", "1038-fff0"));
    assert_mentions(&error, &["1038-fff0"]);
}

// Logitech's tables (m1-logitech)

const RECEIVERS: &str = include_str!("fixtures/devices/logitech/receivers.toml");
const DEVICES: &str = include_str!("fixtures/devices/logitech/devices.toml");

/// The Logitech fixture, as `logitech/receivers.toml` and `logitech/devices.toml`.
fn logitech(receivers: &str, devices: &str) -> Result<String, String> {
    compile_files(&[
        ("logitech/devices.toml", devices),
        ("logitech/receivers.toml", receivers),
    ])
}

/// The compiler's complaint about the Logitech fixture with `old` replaced by
/// `new` in `file` ("receivers" or "devices"); it names that file.
fn logitech_refusal(file: &str, old: &str, new: &str) -> String {
    let (receivers, devices) = match file {
        "receivers" => {
            assert!(RECEIVERS.contains(old), "receivers.toml has no {old:?}");
            (RECEIVERS.replacen(old, new, 1), DEVICES.to_string())
        }
        _ => {
            assert!(DEVICES.contains(old), "devices.toml has no {old:?}");
            (RECEIVERS.to_string(), DEVICES.replacen(old, new, 1))
        }
    };
    let error = logitech(&receivers, &devices).expect_err("the definition should be refused");
    let name = format!("logitech/{file}.toml: ");
    assert!(
        error.starts_with(&name),
        "the message names {name}: {error}"
    );
    error
}

#[test]
fn the_logitech_fixture_compiles_into_its_own_tables() {
    let tables = logitech(RECEIVERS, DEVICES).unwrap();
    for name in [
        "Fixture Lightspeed Receiver",
        "Fixture Gaming Mouse",
        "Fixture New Mouse",
    ] {
        assert!(tables.contains(name), "{name} in {tables}");
    }
    assert!(
        !tables.contains("Family {"),
        "Logitech files aren't SteelSeries families: {tables}"
    );
}

#[test]
fn another_file_under_logitech_is_refused() {
    let error = compile_files(&[("logitech/mice.toml", DEVICES)]).unwrap_err();
    assert!(error.starts_with("logitech/mice.toml: "), "{error}");
    assert_mentions(&error, &["receivers.toml", "devices.toml"]);
}

#[test]
fn an_unknown_receiver_family_is_refused() {
    let error = logitech_refusal("receivers", r#"family = "bolt""#, r#"family = "zigbee""#);
    assert_mentions(&error, &["zigbee"]);
}

#[test]
fn an_unknown_device_kind_is_refused() {
    let error = logitech_refusal("devices", r#"kind = "headset""#, r#"kind = "toaster""#);
    assert_mentions(&error, &["toaster"]);
}

#[test]
fn an_unknown_logitech_field_is_refused() {
    let error = logitech_refusal(
        "devices",
        "famulus = true",
        "famulus = true\ncodename = \"FNM\"",
    );
    assert_mentions(&error, &["codename"]);
    let error = logitech_refusal(
        "receivers",
        "max_devices = 6",
        "max_devices = 6\nunpair = true",
    );
    assert_mentions(&error, &["unpair"]);
}

#[test]
fn a_wpid_twice_is_refused() {
    let error = logitech_refusal("devices", r#"wpids = ["ff22"]"#, r#"wpids = ["FF20"]"#);
    assert_mentions(&error, &["ff20", "Fixture Old Keyboard"]);
}

#[test]
fn a_bad_wpid_is_refused() {
    let error = logitech_refusal("devices", r#"wpids = ["ff22"]"#, r#"wpids = ["ff2"]"#);
    assert_mentions(&error, &["ff2"]);
}

#[test]
fn a_usb_id_twice_within_logitech_is_refused_naming_both_files() {
    // A receiver's USB ID given to a device.
    let error = logitech_refusal("devices", r#"usb = "046d:ff13""#, r#"usb = "046d:ff00""#);
    assert_mentions(&error, &["046d:ff00", "logitech/receivers.toml"]);
    // A wired ID that has a descriptor.
    let error = logitech_refusal("devices", r#""046d:ff11"]"#, r#""046d:ff12"]"#);
    assert_mentions(&error, &["046d:ff12"]);
}

#[test]
fn a_usb_id_in_two_brands_is_refused() {
    let devices = DEVICES.replacen(r#"usb = "046d:ff13""#, r#"usb = "1038:fff0""#, 1);
    let error = compile_files(&[
        ("logitech/devices.toml", &devices),
        ("logitech/receivers.toml", RECEIVERS),
        ("steelseries/fixture.toml", GOOD),
    ])
    .unwrap_err();
    assert_mentions(&error, &["1038:fff0", "steelseries/fixture.toml"]);
}

#[test]
fn a_usb_device_needs_its_interface_and_only_it_has_one() {
    let error = logitech_refusal(
        "devices",
        "usb = \"046d:ff13\"\ninterface = 3\n",
        "usb = \"046d:ff13\"\n",
    );
    assert_mentions(&error, &["Fixture Headset", "interface"]);
    let error = logitech_refusal(
        "devices",
        "registers = [0x07]",
        "registers = [0x07]\ninterface = 2",
    );
    assert_mentions(&error, &["Fixture Old Keyboard", "interface"]);
}

#[test]
fn an_unknown_register_setting_is_refused() {
    let error = logitech_refusal("devices", r#""hand-detection"]"#, r#""hand-waving"]"#);
    assert_mentions(&error, &["hand-waving", "Fixture Old Keyboard"]);
}

#[test]
fn a_protocol_that_isnt_a_version_is_refused() {
    let error = logitech_refusal("devices", "protocol = 4.5", "protocol = 4.55");
    assert_mentions(&error, &["4.55"]);
}
