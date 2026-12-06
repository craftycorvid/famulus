// SPDX-License-Identifier: GPL-3.0-or-later
//! The SteelSeries definitions, as tools/rivalcfg-import made them from
//! rivalcfg 4.17.0, read through the tables the build makes of them.

use famulus_devicedb::*;
use famulus_model::Persistence;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn models() -> impl Iterator<Item = &'static Model> {
    families().iter().flat_map(|f| f.models.iter())
}

fn model(key: &str) -> &'static Model {
    models()
        .find(|m| m.key == key)
        .unwrap_or_else(|| panic!("no model {key}"))
}

fn family_of(key: &str) -> &'static Family {
    families()
        .iter()
        .find(|f| f.models.iter().any(|m| m.key == key))
        .unwrap_or_else(|| panic!("no model {key}"))
}

fn setting(key: &str, id: &str) -> &'static SettingDef {
    family_of(key)
        .settings
        .iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("{key} has no setting {id}"))
}

fn settings() -> impl Iterator<Item = &'static SettingDef> {
    families().iter().flat_map(|f| f.settings.iter())
}

fn usb(product: u16) -> UsbId {
    UsbId {
        vendor: 0x1038,
        product,
    }
}

fn definitions() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("devices/steelseries")
}

// What there is

#[test]
fn there_are_76_usb_ids_as_65_models_in_29_files() {
    assert_eq!(families().len(), 29);
    assert_eq!(models().count(), 65);
    let ids: Vec<UsbId> = models()
        .flat_map(|m| m.usb.iter().map(|(_, id)| *id))
        .collect();
    assert_eq!(ids.len(), 76);
    assert_eq!(
        ids.iter().collect::<BTreeSet<_>>().len(),
        76,
        "all different"
    );
    assert!(ids.iter().all(|id| id.vendor == 0x1038));
}

#[test]
fn the_definitions_directory_holds_the_29_files_and_nothing_else() {
    let mut names: Vec<String> = std::fs::read_dir(definitions())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut files: Vec<String> = families()
        .iter()
        .map(|f| f.file.strip_prefix("steelseries/").unwrap().to_string())
        .collect();
    files.sort();
    assert_eq!(names, files);
    assert_eq!(names.len(), 29);
}

#[test]
fn ten_models_have_a_wired_and_a_wireless_connection() {
    let both: BTreeSet<&str> = models()
        .filter(|m| {
            m.usb.iter().any(|(c, _)| *c == Connection::Wired)
                && m.usb.iter().any(|(c, _)| *c == Connection::Wireless)
        })
        .map(|m| m.key)
        .collect();
    assert_eq!(
        both,
        BTreeSet::from([
            "aerox-3-wireless",
            "aerox-3-wireless-cs2-dragon-lore-edition",
            "aerox-5-wireless",
            "aerox-5-wireless-destiny-2-edition",
            "aerox-5-wireless-diablo-iv-edition",
            "aerox-9-wireless",
            "aerox-9-wireless-wow-edition",
            "prime-mini-wireless",
            "prime-wireless",
            "rival-650-wireless",
        ])
    );
}

#[test]
fn keys_are_names_with_plus_spelled_out() {
    assert_eq!(model("prime-plus").name, "SteelSeries Prime+");
    assert_eq!(model("prime").name, "SteelSeries Prime");
    assert_eq!(model("sensei-raw").name, "SteelSeries Sensei [RAW]");
    assert_eq!(
        model("aerox-9-wireless").name,
        "SteelSeries Aerox 9 Wireless",
        "without the mode"
    );
    for m in models() {
        assert!(
            m.key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                && !m.key.starts_with('-')
                && !m.key.ends_with('-')
                && !m.key.contains("--"),
            "{}",
            m.key
        );
    }
}

#[test]
fn the_kinzu_v2_is_one_model_with_two_wired_usb_ids() {
    assert_eq!(
        model("kinzu-v2").usb,
        [
            (Connection::Wired, usb(0x1366)),
            (Connection::Wired, usb(0x1378))
        ]
    );
}

#[test]
fn wireless_only_mice_have_only_a_wireless_connection() {
    for key in ["rival-3-wireless", "rival-3-wireless-gen-2"] {
        let family = family_of(key);
        assert!(family.connection(Connection::Wired).is_none(), "{key}");
        assert!(family.connection(Connection::Wireless).is_some(), "{key}");
    }
}

#[test]
fn only_the_aerox_9_wireless_is_verified() {
    let verified: Vec<&str> = models()
        .filter(|m| m.support == SupportLevel::Verified)
        .map(|m| m.key)
        .collect();
    assert_eq!(verified, ["aerox-9-wireless"]);
    assert!(
        models()
            .filter(|m| m.key != "aerox-9-wireless")
            .all(|m| m.support == SupportLevel::Reported)
    );
}

// The reference mouse

#[test]
fn the_aerox_9_wireless_is_found_over_both_connections() {
    let wired = find(0x1038, 0x185a, 3).expect("wired");
    assert_eq!(wired.model.key, "aerox-9-wireless");
    assert_eq!(wired.connection.connection, Connection::Wired);
    assert_eq!(wired.connection.readback, None);
    assert_eq!(wired.connection.save.command, [0x11, 0x00]);
    assert_eq!(
        wired.family.sources,
        [
            "devices/aerox9_wireless_wired.py",
            "devices/aerox9_wireless_wireless.py"
        ]
    );

    let wireless = find(0x1038, 0x1858, 3).expect("wireless");
    assert_eq!(wireless.model.key, "aerox-9-wireless");
    assert_eq!(wireless.connection.connection, Connection::Wireless);
    assert_eq!(wireless.connection.readback, Some(64));
    assert_eq!(wireless.connection.save.command, [0x51, 0x00]);
    let battery = wireless.connection.battery.as_ref().unwrap();
    assert_eq!(battery.codec, BatteryCodec::V1);
    assert_eq!(battery.request.command, [0xD2]);

    assert!(find(0x1038, 0x1858, 0).is_none(), "only interface 3");
    let rate = setting("aerox-9-wireless", "polling_rate");
    assert_eq!(rate.command(Connection::Wired), [0x2B]);
    assert_eq!(rate.command(Connection::Wireless), [0x6B]);
}

#[test]
fn every_wireless_connection_reads_its_battery() {
    for family in families() {
        if let Some(wireless) = family.connection(Connection::Wireless) {
            assert!(wireless.battery.is_some(), "{}", family.file);
        }
    }
}

// Settings

#[test]
fn each_rivalcfg_handler_became_the_kind_in_the_spec() {
    let mut codecs = BTreeSet::new();
    for def in settings() {
        let (codec, kind) = match def.codec {
            Codec::Choice => ("choice", Kind::Choice),
            Codec::Range { .. } => ("range", Kind::Range),
            Codec::RangeChoice { .. } => ("range_choice", Kind::Range),
            Codec::MultiDpiRange { .. } => ("multidpi_range", Kind::DpiPresets),
            Codec::MultiDpiRangeChoice { .. } => ("multidpi_range_choice", Kind::DpiPresets),
            Codec::MultiDpiRangeChoiceXy { .. } => ("multidpi_range_choice_xy", Kind::DpiPresets),
            Codec::RgbColor => ("rgbcolor", Kind::Color),
            Codec::ReactiveRgbColor => ("reactive_rgbcolor", Kind::Color),
            Codec::RgbGradient(_) => ("rgbgradient", Kind::Gradient),
            Codec::RgbGradientV2 { .. } => ("rgbgradientv2", Kind::Gradient),
            Codec::Buttons { .. } => ("buttons", Kind::ChoiceMap),
            Codec::NoValue => ("none", Kind::Action),
        };
        assert_eq!(def.kind, kind, "{}", def.id);
        assert_eq!(
            def.allow_off,
            codec == "reactive_rgbcolor",
            "only reactive colours turn off: {}",
            def.id
        );
        codecs.insert(codec);
    }
    assert_eq!(codecs.len(), 12, "every handler is used: {codecs:?}");
}

#[test]
fn every_setting_is_write_only_and_kept_in_flash_unless_its_an_action() {
    for def in settings() {
        let spec = def.spec();
        assert!(!spec.readable, "{}", def.id);
        let expected = if def.kind == Kind::Action {
            Persistence::Volatile
        } else {
            Persistence::Flash
        };
        assert_eq!(spec.persistence, expected, "{}", def.id);
    }
}

#[test]
fn every_setting_but_an_action_has_a_default_that_fits() {
    for def in settings() {
        let spec = def.spec();
        match &spec.default {
            Some(default) => {
                assert_eq!(spec.validate(default).as_ref(), Ok(default), "{}", def.id)
            }
            None => assert_eq!(
                spec.kind,
                Kind::Action,
                "rivalcfg gives {} a default",
                def.id
            ),
        }
    }
}

#[test]
fn no_choice_is_a_number_written_as_text() {
    for def in settings() {
        for choice in def.spec().choices {
            if let Value::String(text) = &choice.0 {
                assert!(text.parse::<i64>().is_err(), "{}: {text}", def.id);
            }
        }
    }
}

#[test]
fn dpi_polling_rate_and_timers_have_their_roles_units_and_groups() {
    for def in settings() {
        let spec = def.spec();
        if def.id.starts_with("sensitivity") {
            assert_eq!(spec.role.as_deref(), Some("dpi"), "{}", def.id);
            assert_eq!(spec.unit, " DPI", "{}", def.id);
            assert_eq!(spec.group, Group::Performance, "{}", def.id);
        }
        if def.id == "polling_rate" {
            assert_eq!(spec.role.as_deref(), Some("polling_rate"));
            assert_eq!(spec.unit, " Hz");
            assert_eq!(spec.group, Group::Performance);
        }
        if def.id.ends_with("_timer") {
            assert_eq!(spec.group, Group::Power, "{}", def.id);
        }
        if def.kind == Kind::Color || def.kind == Kind::Gradient {
            assert_eq!(spec.group, Group::Lighting, "{}", def.id);
        }
        if def.kind == Kind::ChoiceMap {
            assert_eq!(spec.group, Group::Input, "{}", def.id);
        }
    }
    let sleep = setting("aerox-9-wireless", "sleep_timer").spec();
    assert_eq!(sleep.role.as_deref(), Some("sleep_timer"));
    assert_eq!(sleep.unit, " min");
    assert_eq!((sleep.minimum, sleep.maximum), (0, 20));
    assert_eq!(setting("aerox-9-wireless", "dim_timer").spec().unit, " s");
    let rate = setting("aerox-9-wireless", "polling_rate").spec();
    assert_eq!(rate.choices[0].1, "125 Hz");
    assert_eq!(rate.default, Some(json!(1000)));
}

#[test]
fn the_reference_mouse_has_rivalcfgs_settings_and_defaults() {
    let ids: Vec<&str> = family_of("aerox-9-wireless")
        .settings
        .iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(
        ids,
        [
            "sensitivity",
            "polling_rate",
            "z1_color",
            "z2_color",
            "z3_color",
            "reactive_color",
            "sleep_timer",
            "dim_timer",
            "rainbow_effect",
            "default_lighting"
        ]
    );
    let spec = |id| setting("aerox-9-wireless", id).spec();
    assert_eq!(
        spec("sensitivity").default,
        Some(json!([400, 800, 1200, 2400, 3200]))
    );
    assert_eq!(spec("sensitivity").max_items, 5);
    assert_eq!(spec("z1_color").default, Some(json!("#ff0000")), "red");
    assert_eq!(spec("z2_color").default, Some(json!("#00ff00")), "lime");
    assert_eq!(spec("reactive_color").default, Some(Value::Null), "off");
    assert_eq!(spec("rainbow_effect").kind, Kind::Action);
}

#[test]
fn buttons_offer_the_mouses_buttons_its_specials_and_rivalcfgs_keys() {
    // The Aerox 3 Wireless has scroll buttons; the Prime has scroll actions.
    for (key, specials) in [
        ("aerox-3-wireless", &["disabled", "dpi"][..]),
        ("prime", &["disabled", "dpi", "scrollup", "scrolldown"][..]),
    ] {
        let def = setting(key, "buttons_mapping");
        let values: Vec<String> = def
            .choices
            .iter()
            .map(|c| serde_json::from_str::<String>(c.value).unwrap())
            .collect();
        let buttons: Vec<String> = def
            .keys
            .iter()
            .map(|k| serde_json::from_str::<String>(k.value).unwrap())
            .collect();
        assert!(
            values.starts_with(&buttons),
            "{key}: the buttons come first"
        );
        for special in specials {
            assert!(values.contains(&special.to_string()), "{key}: {special}");
        }
        assert_eq!(
            values.len(),
            buttons.len() + specials.len() + 120 + 6,
            "{key}: 120 keys and 6 media keys"
        );
        let choice = |value: &str| {
            def.choices
                .iter()
                .find(|c| c.value == format!("{value:?}"))
                .unwrap_or_else(|| panic!("{key}: no {value}"))
        };
        assert_eq!(choice("pageup").bytes, [0x51, 0x4B]);
        assert!(choice("pageup").aliases.contains(&"pgup"));
        assert_eq!(choice("mute").bytes, [0x61, 0xE2]);
        assert_eq!(choice("disabled").aliases, ["disable"]);
        assert_eq!(def.spec().key_choices.len(), buttons.len());
    }
    let aerox = setting("aerox-3-wireless", "buttons_mapping").spec();
    assert_eq!(aerox.keys[0], (json!("button1"), "Button 1".to_string()));
    assert_eq!(aerox.keys[6], (json!("scrollup"), "Scroll up".to_string()));
    let default = aerox.default.unwrap();
    assert_eq!(default[5], json!(["button6", "dpi"]));
}

#[test]
fn gradients_take_up_to_14_stops() {
    let v1 = setting("rival-600", "logo_color").spec();
    assert_eq!(v1.kind, Kind::Gradient);
    assert_eq!((v1.minimum, v1.maximum, v1.max_items), (0, 65535, 14));
    assert_eq!(
        v1.default,
        Some(json!({
            "duration": 1000,
            "stops": [[0, "#ff0000"], [33, "#00ff00"], [66, "#0000ff"]]
        }))
    );
    let v2 = setting("rival-700", "logo_color").spec();
    assert_eq!((v2.minimum, v2.maximum, v2.max_items), (0, 30000, 14));
}

#[test]
fn the_rival_3_gen_2s_xy_presets_are_one_dpi_per_preset() {
    let spec = setting("rival-3-gen-2", "sensitivity").spec();
    assert_eq!(spec.kind, Kind::DpiPresets);
    assert_eq!(spec.default, Some(json!([800, 1600])));
}

// Provenance

#[test]
fn every_file_names_its_sources_version_author_and_licence() {
    for family in families() {
        let text = std::fs::read_to_string(
            definitions().join(family.file.strip_prefix("steelseries/").unwrap()),
        )
        .unwrap();
        let header: String = text
            .lines()
            .take_while(|l| l.starts_with('#'))
            .map(|l| l.trim_start_matches('#').trim())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(!family.sources.is_empty(), "{}", family.file);
        for needle in family
            .sources
            .iter()
            .copied()
            .chain(["rivalcfg 4.17.0", "Fabien Loison and contributors", "WTFPL"])
            .chain(["tools/rivalcfg-import", "Don't edit by hand"])
        {
            assert!(
                header.contains(needle),
                "{}: {needle:?} in {header:?}",
                family.file
            );
        }
    }
}

#[test]
fn a_button_named_like_a_special_of_the_same_bytes_keeps_the_specials_aliases() {
    // The Rival 3's scroll buttons send what its scroll actions send, so
    // rivalcfg's "scrolldn" and "scrolldwn" mean the scrolldown button there.
    let def = setting("rival-3", "buttons_mapping");
    let scrolldown = def
        .choices
        .iter()
        .find(|c| c.value == "\"scrolldown\"")
        .unwrap();
    assert_eq!(scrolldown.bytes, [0x32]);
    // In the order every other scroll-down action lists them.
    assert_eq!(scrolldown.aliases, ["scrolldwn", "scrolldn"]);
}

// Logitech, as tools/solaar-import made it from Solaar 1.1.20 (m1-logitech)

mod logitech {
    use famulus_devicedb::logitech::*;
    use famulus_devicedb::{SupportLevel, UsbId};
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    fn logitech() -> &'static Tables {
        tables()
    }

    fn files() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("devices/logitech")
    }

    /// Every USB ID in the Logitech tables, each with what lists it.
    fn usb_ids() -> Vec<(UsbId, String)> {
        let t = logitech();
        t.receivers
            .iter()
            .map(|r| (r.usb, r.name.to_string()))
            .chain(
                t.devices
                    .iter()
                    .filter_map(|d| Some((d.usb?.0, d.name.to_string()))),
            )
            .chain(t.wired.iter().map(|id| (*id, "wired".to_string())))
            .collect()
    }

    #[test]
    fn there_are_solaars_25_receivers_by_family() {
        let mut families: BTreeMap<String, usize> = BTreeMap::new();
        for r in logitech().receivers {
            *families.entry(format!("{:?}", r.family)).or_default() += 1;
        }
        assert_eq!(
            families,
            BTreeMap::from([
                ("Bolt".to_string(), 1),
                ("Lightspeed".to_string(), 8),
                ("Mhz27".to_string(), 1),
                ("Nano".to_string(), 13),
                ("Unifying".to_string(), 2),
            ])
        );
        let bolt = logitech().receiver(0x046d, 0xc548, 2).expect("Bolt");
        assert_eq!(
            (bolt.family, bolt.max_devices),
            (ReceiverFamily::Bolt, Some(6))
        );
        let lenovo = logitech()
            .receiver(0x17ef, 0x6042, 1)
            .expect("Lenovo's nano");
        assert_eq!(lenovo.family, ReceiverFamily::Nano);
    }

    #[test]
    fn there_are_solaars_112_descriptors_and_the_pro_x_2_dex() {
        let devices = logitech().devices;
        assert_eq!(devices.len(), 113);
        let ours: Vec<&str> = devices
            .iter()
            .filter(|d| d.famulus)
            .map(|d| d.name)
            .collect();
        assert_eq!(ours, ["PRO X 2 DEX"]);
        let dex = logitech().by_wpid(0x40b8).expect("the DEX");
        assert_eq!(dex.name, "PRO X 2 DEX");
        assert_eq!(dex.kind, DeviceType::Mouse);
        // Its cable, found at the spec's criterion 11.
        assert_eq!(
            dex.usb.map(|(usb, interface)| (usb.to_string(), interface)),
            Some(("046d:c0a0".to_string(), 2))
        );
    }

    #[test]
    fn every_usb_id_and_wpid_is_listed_once() {
        let ids = usb_ids();
        let mut seen = BTreeMap::new();
        for (id, what) in &ids {
            assert!(seen.insert(*id, what).is_none(), "{id} twice: {what}");
        }
        let mut wpids = BTreeMap::new();
        for d in logitech().devices {
            for wpid in d.wpids {
                assert!(wpids.insert(*wpid, d.name).is_none(), "{wpid:04x} twice");
            }
        }
        assert_eq!(wpids.len(), 88, "Solaar's 87 and the DEX's");
    }

    #[test]
    fn solaars_wired_ranges_are_all_there_the_described_ones_from_their_descriptors() {
        let range = (0xc07d..=0xc094).chain(0xc32b..=0xc344);
        let mut described = 0;
        for product in range {
            let id = UsbId {
                vendor: 0x046d,
                product,
            };
            if logitech().wired.contains(&id) {
                assert!(
                    matches!(
                        logitech().usb_device(0x046d, product, WIRED_INTERFACE),
                        Some(UsbDevice::Unnamed(_))
                    ),
                    "{id}"
                );
            } else {
                let device = logitech()
                    .devices
                    .iter()
                    .find(|d| d.usb.is_some_and(|(usb, _)| usb == id))
                    .unwrap_or_else(|| panic!("{id} is neither wired nor described"));
                assert!(device.usb.is_some());
                described += 1;
            }
        }
        assert_eq!(described, 22);
        assert_eq!(logitech().wired.len(), 50 - 22);
        let g502 = logitech().usb_device(0x046d, 0xc07d, 1);
        assert!(
            matches!(g502, Some(UsbDevice::Known(d)) if d.name == "G502 Gaming Mouse"),
            "on its descriptor's interface: {g502:?}"
        );
    }

    #[test]
    fn only_the_reference_hardware_is_verified() {
        let receivers: Vec<String> = logitech()
            .receivers
            .iter()
            .filter(|r| r.support == SupportLevel::Verified)
            .map(|r| r.usb.to_string())
            .collect();
        assert_eq!(receivers, ["046d:c54d"]);
        let devices: Vec<&str> = logitech()
            .devices
            .iter()
            .filter(|d| d.support == SupportLevel::Verified)
            .map(|d| d.name)
            .collect();
        assert_eq!(devices, ["PRO X Wireless Gaming Headset", "PRO X 2 DEX"]);
        assert!(
            logitech()
                .receivers
                .iter()
                .map(|r| r.support)
                .chain(logitech().devices.iter().map(|d| d.support))
                .all(|s| matches!(s, SupportLevel::Verified | SupportLevel::Reported))
        );
    }

    #[test]
    fn the_dex_is_one_entry_behind_its_receiver_and_over_its_cable() {
        let Some(UsbDevice::Known(cable)) = logitech().usb_device(0x046d, 0xc0a0, 2) else {
            panic!("the DEX over its cable")
        };
        let behind = logitech()
            .by_wpid(0x40b8)
            .expect("the DEX behind its receiver");
        assert!(std::ptr::eq(cable, behind), "{cable:?}");
        assert_eq!(cable.name, "PRO X 2 DEX");
        assert_eq!(cable.support, SupportLevel::Verified);
        // HID++ is on interface 2 only.
        assert!(logitech().usb_device(0x046d, 0xc0a0, 0).is_none());
    }

    #[test]
    fn the_reference_headset_is_on_interface_3() {
        let Some(UsbDevice::Known(headset)) = logitech().usb_device(0x046d, 0x0aba, 3) else {
            panic!("the PRO X headset")
        };
        assert_eq!(headset.name, "PRO X Wireless Gaming Headset");
        assert_eq!(headset.kind, DeviceType::Headset);
        assert_eq!(headset.protocol, Some(Protocol { major: 2, minor: 0 }));
        let headsets = logitech()
            .devices
            .iter()
            .filter(|d| d.kind == DeviceType::Headset)
            .count();
        assert_eq!(headsets, 6);
    }

    #[test]
    fn hid_pp_1_0_descriptors_keep_their_register_settings() {
        let with: Vec<&Device> = logitech()
            .devices
            .iter()
            .filter(|d| !d.settings.is_empty())
            .collect();
        assert_eq!(with.len(), 19);
        let k800 = with
            .iter()
            .find(|d| d.name == "Wireless Illuminated Keyboard K800")
            .unwrap();
        assert_eq!(k800.settings, ["fn-swap", "hand-detection"]);
        let performance = with
            .iter()
            .find(|d| d.name == "Performance Mouse MX")
            .unwrap();
        assert_eq!(
            performance.settings,
            ["dpi-old", "smooth-scroll", "side-scroll"]
        );
        let ex110 = logitech()
            .devices
            .iter()
            .find(|d| d.name == "Wireless Keyboard EX110")
            .unwrap();
        assert_eq!(ex110.registers, [0x07]);
        assert_eq!(ex110.protocol, Some(Protocol { major: 1, minor: 0 }));
    }

    #[test]
    fn the_directory_holds_the_two_files_and_each_names_its_sources() {
        let mut names: Vec<String> = std::fs::read_dir(files())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["devices.toml", "receivers.toml"]);
        for (name, sources) in [
            ("receivers.toml", &["logitech_receiver/base_usb.py"][..]),
            (
                "devices.toml",
                &[
                    "logitech_receiver/descriptors.py",
                    "logitech_receiver/base.py",
                    "logitech_receiver/settings_templates.py",
                ][..],
            ),
        ] {
            let text = std::fs::read_to_string(files().join(name)).unwrap();
            let header: String = text
                .lines()
                .take_while(|l| l.starts_with('#'))
                .map(|l| l.trim_start_matches('#').trim())
                .collect::<Vec<_>>()
                .join(" ");
            for needle in sources.iter().copied().chain([
                "Solaar 1.1.20",
                "Copyright (C) 2012-2013 Daniel Pavel",
                "GPL-2.0-or-later",
                "tools/solaar-import",
                "Don't edit by hand",
            ]) {
                assert!(header.contains(needle), "{name}: {needle:?} in {header:?}");
            }
        }
    }
}
