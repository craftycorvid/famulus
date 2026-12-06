// SPDX-License-Identifier: GPL-3.0-or-later
//! The tables the build makes of `tests/fixtures/devices`, the same way it
//! makes the real ones of `devices`, read through the crate's lookups.

use famulus_devicedb::*;
use famulus_model::{Choice, Persistence, SettingSpec};
use serde_json::{Value, json};

include!(concat!(env!("OUT_DIR"), "/fixture_tables.rs"));

const VENDOR: u16 = 0x1038;

fn setting(id: &str) -> &'static SettingDef {
    FAMILIES[0]
        .settings
        .iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("no setting {id}"))
}

fn spec_of(id: &str) -> SettingSpec {
    setting(id).spec()
}

fn usb(product: u16) -> UsbId {
    UsbId {
        vendor: VENDOR,
        product,
    }
}

// Finding a model

#[test]
fn a_usb_id_and_interface_find_the_model_and_its_connection() {
    let found = find_in(FAMILIES, VENDOR, 0xfff1, 3).expect("found");
    assert_eq!(found.model.key, "fixture-mouse");
    assert_eq!(found.model.name, "Fixture Mouse");
    assert_eq!(found.model.support, SupportLevel::Verified);
    assert_eq!(found.connection.connection, Connection::Wireless);
    assert_eq!(found.usb, usb(0xfff1));
    assert_eq!(found.family.file, "fixture.toml");
    assert_eq!(
        found.family.sources,
        ["devices/fixture_wired.py", "devices/fixture_wireless.py"]
    );
}

#[test]
fn usb_ids_are_hex_in_either_case() {
    let found = find_in(FAMILIES, VENDOR, 0xfff3, 3).expect("found");
    assert_eq!(found.model.key, "fixture-mouse-plus");
    assert_eq!(found.model.support, SupportLevel::Reported);
    assert_eq!(found.connection.connection, Connection::Wired);
}

#[test]
fn another_interface_product_or_vendor_finds_nothing() {
    assert!(
        find_in(FAMILIES, VENDOR, 0xfff0, 0).is_none(),
        "interface 0"
    );
    assert!(find_in(FAMILIES, VENDOR, 0xfff4, 3).is_none());
    assert!(find_in(FAMILIES, 0x046d, 0xfff0, 3).is_none());
}

#[test]
fn a_model_lists_its_usb_ids_by_connection() {
    let models = FAMILIES[0].models;
    assert_eq!(
        models[0].usb,
        [
            (Connection::Wired, usb(0xfff0)),
            (Connection::Wireless, usb(0xfff1))
        ]
    );
    assert_eq!(
        models[1].usb,
        [
            (Connection::Wired, usb(0xfff2)),
            (Connection::Wired, usb(0xfff3))
        ]
    );
}

#[test]
fn usb_ids_print_as_vendor_and_product() {
    assert_eq!(usb(0x185a).to_string(), "1038:185a");
}

// Connections

#[test]
fn each_connection_keeps_its_interface_readback_and_requests() {
    let family = &FAMILIES[0];
    let wired = family.connection(Connection::Wired).unwrap();
    assert_eq!(wired.interface, 3);
    assert_eq!(wired.readback, None);
    assert_eq!(
        wired.save,
        Request {
            report: Report::Output,
            command: &[0x11, 0x00],
            packet_length: 0,
            response_length: 0,
        }
    );
    let battery = wired.battery.as_ref().unwrap();
    assert_eq!(battery.codec, BatteryCodec::V1);
    assert_eq!(battery.request.command, [0x92]);
    assert_eq!(battery.request.response_length, 2);
    let firmware = wired.firmware.as_ref().unwrap();
    assert_eq!(firmware.command, [0x10]);
    assert_eq!(firmware.response_length, 2);

    let wireless = family.connection(Connection::Wireless).unwrap();
    assert_eq!(wireless.readback, Some(64));
    assert_eq!(wireless.save.packet_length, 64);
    let battery = wireless.battery.as_ref().unwrap();
    assert_eq!(battery.codec, BatteryCodec::V2);
    assert_eq!(battery.request.report, Report::Feature);
    assert_eq!(battery.request.response_length, 3);
    assert!(wireless.firmware.is_none());
}

// Settings and their specs

#[test]
fn commands_differ_by_connection() {
    let rate = setting("polling_rate");
    assert_eq!(rate.command(Connection::Wired), [0x2B]);
    assert_eq!(rate.command(Connection::Wireless), [0x6B]);
}

#[test]
fn the_report_type_suffix_and_packet_length_are_kept() {
    let lighting = setting("default_lighting");
    assert_eq!(lighting.report, Report::Feature);
    assert_eq!(lighting.packet_length, 64);
    assert_eq!(setting("polling_rate").report, Report::Output);
    assert_eq!(setting("lift_off").suffix, [0x00, 0x01]);
    assert!(setting("polling_rate").suffix.is_empty());
}

#[test]
fn a_choice_becomes_a_write_only_flash_spec_with_its_default() {
    let spec = spec_of("polling_rate");
    assert_eq!(spec.id, "polling_rate");
    assert_eq!(spec.label, "Polling rate");
    assert_eq!(spec.description, "Set polling rate (Hz)");
    assert_eq!(spec.kind, Kind::Choice);
    assert_eq!(spec.group, Group::Performance);
    assert_eq!(spec.role.as_deref(), Some("polling_rate"));
    assert_eq!(spec.unit, "Hz");
    assert_eq!(
        spec.choices,
        [
            Choice(json!(125), "125 Hz".into()),
            Choice(json!(1000), "1000 Hz".into())
        ]
    );
    assert!(!spec.readable);
    assert_eq!(spec.persistence, Persistence::Flash);
    assert_eq!(spec.default, Some(json!(1000)));
    assert_eq!(setting("polling_rate").choices[0].bytes, [0x03]);
    assert_eq!(spec_of("default_lighting").default, Some(json!("rainbow")));
}

#[test]
fn a_range_becomes_its_bounds_and_unit() {
    let spec = spec_of("sleep_timer");
    assert_eq!(spec.kind, Kind::Range);
    assert_eq!(spec.group, Group::Power);
    assert_eq!((spec.minimum, spec.maximum, spec.step), (0, 20, 1));
    assert_eq!(spec.unit, "minutes");
    assert_eq!(spec.default, Some(json!(5)));
}

#[test]
fn dpi_presets_have_their_range_and_most_presets() {
    let spec = spec_of("sensitivity");
    assert_eq!(spec.kind, Kind::DpiPresets);
    assert_eq!(spec.role.as_deref(), Some("dpi"));
    assert_eq!((spec.minimum, spec.maximum, spec.step), (100, 400, 100));
    assert_eq!(spec.max_items, 2);
    assert_eq!(spec.default, Some(json!([100, 400])));
    assert_eq!(spec_of("sensitivity_flags").default, None, "none given");
}

#[test]
fn colours_are_lowercase_and_off_is_null() {
    let logo = spec_of("logo_color");
    assert_eq!(logo.kind, Kind::Color);
    assert!(!logo.allow_off);
    assert_eq!(logo.default, Some(json!("#ff0000")));
    let reactive = spec_of("reactive_color");
    assert!(reactive.allow_off);
    assert_eq!(reactive.default, Some(Value::Null));
}

#[test]
fn a_gradient_bounds_its_duration_and_stops() {
    let spec = spec_of("logo_gradient");
    assert_eq!(spec.kind, Kind::Gradient);
    assert_eq!(spec.group, Group::Lighting);
    assert_eq!((spec.minimum, spec.maximum), (0, 65535));
    assert_eq!(spec.max_items, 14);
    assert_eq!(
        spec.default,
        Some(json!({
            "duration": 1000,
            "stops": [[0, "#ff00e1"], [33, "#ffea00"], [66, "#00ccff"]]
        }))
    );
    assert_eq!(spec_of("wheel_gradient").default, Some(json!("#00ff00")));
}

#[test]
fn buttons_become_a_choice_map_with_every_choice_for_every_button() {
    let spec = spec_of("buttons_mapping");
    assert_eq!(spec.kind, Kind::ChoiceMap);
    assert_eq!(spec.group, Group::Input);
    assert_eq!(
        spec.keys,
        [
            (json!("button1"), "Button 1".to_string()),
            (json!("button2"), "Button 2".to_string()),
            (json!("button6"), "Button 6".to_string()),
        ]
    );
    let values: Vec<Value> = [
        "button1", "button2", "button6", "disabled", "dpi", "pageup", "mute",
    ]
    .iter()
    .map(|v| json!(v))
    .collect();
    assert_eq!(spec.key_choices.len(), 3);
    for (key, choices) in &spec.key_choices {
        let offered: Vec<Value> = choices.iter().map(|c| c.0.clone()).collect();
        assert_eq!(offered, values, "for {key}");
    }
    assert_eq!(
        spec.default,
        Some(json!([
            ["button1", "button1"],
            ["button2", "button2"],
            ["button6", "dpi"]
        ]))
    );
    let def = setting("buttons_mapping");
    let offsets: Vec<usize> = def.keys.iter().map(|k| k.offset).collect();
    assert_eq!(offsets, [0, 5, 10]);
    let pageup = def.choices.iter().find(|c| c.label == "PageUp").unwrap();
    assert_eq!(pageup.bytes, [0x51, 0x4B]);
    assert_eq!(pageup.aliases, ["pgup"]);
}

#[test]
fn an_action_is_write_only_and_never_stored() {
    let spec = spec_of("rainbow_effect");
    assert_eq!(spec.kind, Kind::Action);
    assert!(!spec.readable);
    assert_eq!(spec.persistence, Persistence::Volatile);
    assert_eq!(spec.default, None);
}

#[test]
fn every_default_fits_its_own_spec() {
    for def in FAMILIES[0].settings {
        let spec = def.spec();
        if let Some(default) = &spec.default {
            assert_eq!(spec.validate(default).as_ref(), Ok(default), "{}", def.id);
        }
    }
}

// Codec parameters

#[test]
fn each_codec_keeps_its_parameters() {
    assert_eq!(setting("polling_rate").codec, Codec::Choice);
    assert_eq!(
        setting("sleep_timer").codec,
        Codec::Range {
            output: (0, 0x124F80, 60000),
            length: 3
        }
    );
    assert_eq!(
        setting("lift_off").codec,
        Codec::RangeChoice {
            output: &[(400, 1), (800, 2), (1200, 3)],
            length: 1
        }
    );
    assert_eq!(
        setting("sensitivity").codec,
        Codec::MultiDpiRangeChoice {
            output: &[(100, 0x04), (200, 0x06), (300, 0x09), (400, 0x0B)],
            length: 1,
            first_preset: 0
        }
    );
    assert_eq!(
        setting("sensitivity_flags").codec,
        Codec::MultiDpiRange {
            output: (1, 4, 1),
            length: 2,
            first_preset: 1,
            count: DpiCount::Flag
        }
    );
    assert_eq!(
        setting("sensitivity_xy").codec,
        Codec::MultiDpiRangeChoiceXy {
            output: &[(100, 0x04), (200, 0x06), (300, 0x09), (400, 0x0B)],
            length: 2,
            first_preset: 0,
            xy: XyMapping::XxYy
        }
    );
    assert_eq!(setting("logo_color").codec, Codec::RgbColor);
    assert_eq!(setting("reactive_color").codec, Codec::ReactiveRgbColor);
    assert_eq!(
        setting("logo_gradient").codec,
        Codec::RgbGradient(GradientHeader {
            header_length: 26,
            led_id_offsets: &[0, 5],
            duration_offset: 6,
            duration_length: 2,
            repeat_offset: 22,
            triggers_offset: 23,
            color_count_offset: 25,
            led_id: 1,
        })
    );
    assert_eq!(
        setting("wheel_gradient").codec,
        Codec::RgbGradientV2 {
            color_field_length: 139,
            duration_length: 2,
            led_id: 0
        }
    );
    assert_eq!(
        setting("buttons_mapping").codec,
        Codec::Buttons { field_length: 5 }
    );
    assert_eq!(setting("rainbow_effect").codec, Codec::NoValue);
}

// Logitech (m1-logitech)

mod logitech {
    use super::LOGITECH;
    use famulus_devicedb::logitech::*;
    use famulus_devicedb::{SupportLevel, UsbId};

    fn usb(vendor: u16, product: u16) -> UsbId {
        UsbId { vendor, product }
    }

    #[test]
    fn a_receiver_is_found_by_usb_id_on_its_interface() {
        let r = LOGITECH.receiver(0x046d, 0xff00, 2).expect("found");
        assert_eq!(r.name, "Fixture Lightspeed Receiver");
        assert_eq!(r.usb, usb(0x046d, 0xff00));
        assert_eq!(r.family, ReceiverFamily::Lightspeed);
        assert_eq!(r.max_devices, None, "the receiver says");
        assert_eq!(r.support, SupportLevel::Verified);
        assert!(
            LOGITECH.receiver(0x046d, 0xff00, 1).is_none(),
            "another interface"
        );
        assert!(LOGITECH.receiver(0x046d, 0xff12, 1).is_none(), "a device");

        let bolt = LOGITECH.receiver(0x046d, 0xff01, 2).expect("found");
        assert_eq!(
            (bolt.family, bolt.max_devices),
            (ReceiverFamily::Bolt, Some(6))
        );
        let nano = LOGITECH
            .receiver(0x17ef, 0xff02, 1)
            .expect("another vendor");
        assert_eq!(nano.family, ReceiverFamily::Nano);
        assert_eq!(LOGITECH.receivers.len(), 3);
    }

    #[test]
    fn a_device_is_found_by_usb_id_on_its_interface() {
        let Some(UsbDevice::Known(headset)) = LOGITECH.usb_device(0x046d, 0xff13, 3) else {
            panic!("the headset")
        };
        assert_eq!(headset.name, "Fixture Headset");
        assert_eq!(headset.kind, DeviceType::Headset);
        assert_eq!(headset.usb, Some((usb(0x046d, 0xff13), 3)));
        assert_eq!(headset.protocol, Some(Protocol { major: 2, minor: 0 }));
        assert!(headset.wpids.is_empty());
        assert!(
            LOGITECH.usb_device(0x046d, 0xff13, 2).is_none(),
            "another interface"
        );
        assert!(
            LOGITECH.usb_device(0x046d, 0xff00, 2).is_none(),
            "a receiver"
        );
    }

    #[test]
    fn a_wired_id_from_solaars_ranges_names_itself_on_interface_2() {
        let Some(UsbDevice::Unnamed(id)) = LOGITECH.usb_device(0x046d, 0xff11, WIRED_INTERFACE)
        else {
            panic!("unnamed")
        };
        assert_eq!(id, usb(0x046d, 0xff11));
        assert!(LOGITECH.usb_device(0x046d, 0xff11, 1).is_none());
        assert_eq!(LOGITECH.wired, [usb(0x046d, 0xff10), usb(0x046d, 0xff11)]);
    }

    #[test]
    fn a_device_is_found_by_any_of_its_wpids() {
        let mouse = LOGITECH
            .by_wpid(0xff21)
            .expect("its second wpid, written in capitals");
        assert_eq!(mouse.name, "Fixture Gaming Mouse");
        assert_eq!(mouse.wpids, [0xff20, 0xff21]);
        assert_eq!(mouse.usb, Some((usb(0x046d, 0xff12), 1)), "and its cable");
        assert_eq!(mouse.protocol, Some(Protocol { major: 4, minor: 5 }));
        assert!(!mouse.famulus);
        assert!(LOGITECH.by_wpid(0xff99).is_none());
    }

    #[test]
    fn hid_pp_1_0_devices_keep_their_registers_and_register_settings() {
        let keyboard = LOGITECH.by_wpid(0xff22).expect("found");
        assert_eq!(keyboard.kind, DeviceType::Keyboard);
        assert_eq!(keyboard.protocol, Some(Protocol { major: 1, minor: 0 }));
        assert_eq!(keyboard.registers, [0x07]);
        assert_eq!(keyboard.settings, ["fn-swap", "hand-detection"]);
    }

    #[test]
    fn a_device_famulus_lists_says_so_and_may_have_no_protocol() {
        let mouse = LOGITECH.by_wpid(0xff23).expect("found");
        assert!(mouse.famulus);
        assert_eq!(mouse.protocol, None);
        assert_eq!(mouse.support, SupportLevel::Verified);
        assert_eq!(LOGITECH.devices.len(), 4);
    }
}
