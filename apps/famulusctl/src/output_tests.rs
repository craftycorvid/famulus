// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use famulus_ipc::Event;
use famulus_model::{
    Battery, BatteryState, Choice, DeviceInfo, DeviceKind, DeviceStatus, EffectSpec, Group, Kind,
    ParamSpec, SettingSpec, Snapshot, SupportLevel,
};
use serde_json::{Value, json};

fn device(id: &str, kind: DeviceKind, name: &str) -> DeviceStatus {
    DeviceStatus {
        info: DeviceInfo {
            id: id.into(),
            name: name.into(),
            kind,
            driver: "demo".into(),
            support: SupportLevel::Verified,
            via: None,
        },
        online: true,
        battery: None,
    }
}

fn charge(level: u8, state: BatteryState) -> Option<Battery> {
    Some(Battery {
        level: Some(level),
        state,
        voltage_mv: None,
    })
}

#[test]
fn an_empty_list_says_so() {
    assert_eq!(table(&[]), "No devices.\n");
}

#[test]
fn the_table_has_aligned_columns() {
    let mut mouse = device("demo:mouse", DeviceKind::Mouse, "PRO X SUPERLIGHT (demo)");
    mouse.battery = charge(73, BatteryState::Discharging);
    let mut headset = device("demo:headset", DeviceKind::Headset, "Arctis Nova 7 (demo)");
    headset.battery = charge(100, BatteryState::Charging);
    let mut asleep = device("logitech:0CBB4C34", DeviceKind::Mouse, "G502 X PLUS");
    asleep.online = false;
    asleep.info.via = Some("logitech:receiver".into());
    assert_eq!(
        table(&[mouse, headset, asleep]),
        "\
ID                 KIND     STATE    BATTERY        NAME
demo:mouse         mouse    online   73%            PRO X SUPERLIGHT (demo)
demo:headset       headset  online   100% charging  Arctis Nova 7 (demo)
logitech:0CBB4C34  mouse    offline  -              G502 X PLUS (via logitech:receiver)
"
    );
}

#[test]
fn events_are_one_line_each() {
    let mut mouse = device("demo:mouse", DeviceKind::Mouse, "PRO X SUPERLIGHT (demo)");
    mouse.online = false;
    let cases = [
        (
            Event::DeviceAdded(mouse),
            "added    demo:mouse  PRO X SUPERLIGHT (demo)",
        ),
        (
            Event::DeviceRemoved {
                device: "demo:mouse".into(),
            },
            "removed  demo:mouse",
        ),
        (
            Event::DeviceOnline {
                device: "demo:mouse".into(),
                online: true,
            },
            "online   demo:mouse",
        ),
        (
            Event::DeviceOnline {
                device: "demo:mouse".into(),
                online: false,
            },
            "offline  demo:mouse",
        ),
        (
            Event::BatteryChanged {
                device: "demo:mouse".into(),
                battery: charge(40, BatteryState::Charging),
            },
            "battery  demo:mouse  40% charging",
        ),
        (
            Event::BatteryChanged {
                device: "demo:mouse".into(),
                battery: None,
            },
            "battery  demo:mouse  -",
        ),
        (
            Event::SettingChanged {
                device: "demo:mouse".into(),
                setting: "dpi_extended".into(),
                value: json!([["X", 800], ["Y", 800]]),
            },
            r#"setting  demo:mouse  dpi_extended = [["X",800],["Y",800]]"#,
        ),
    ];
    for (event, line) in cases {
        assert_eq!(event_line(&event), line);
    }
}

fn snapshot(profile: i64) -> Snapshot {
    let mut status = device("demo:mouse", DeviceKind::Mouse, "Demo mouse");
    status.battery = charge(73, BatteryState::Discharging);
    let hz = |v: i64| Choice(json!(v), format!("{v} Hz"));
    Snapshot {
        status,
        details: vec![("Connection".into(), "Lightspeed receiver".into())],
        settings: vec![
            SettingSpec::new("sidetone", "Sidetone", Kind::Range, Group::Audio).range(0, 128, 1),
            SettingSpec::new(
                "onboard_profiles",
                "Onboard profiles",
                Kind::Choice,
                Group::Performance,
            )
            .description("While a profile is on, the mouse uses its own settings.")
            .choices(vec![
                Choice(json!(0), "Disabled".into()),
                Choice(json!(1), "Profile 1".into()),
            ]),
            SettingSpec::new(
                "report_rate",
                "Report rate",
                Kind::Choice,
                Group::Performance,
            )
            .choices(vec![hz(125), hz(500), hz(1000)])
            .locked_by("onboard_profiles", vec![json!(0)]),
            SettingSpec::new("auto_off", "Inactive time", Kind::Range, Group::Power)
                .range(0, 90, 5)
                .unit(" min"),
            SettingSpec::new("color", "Logo color", Kind::Color, Group::Lighting)
                .allow_off()
                .write_only(),
            SettingSpec::new(
                "sensitivity",
                "Presets",
                Kind::DpiPresets,
                Group::Performance,
            )
            .range(100, 18000, 100)
            .max_items(5)
            .write_only(),
        ],
        values: serde_json::Map::from_iter([
            ("sidetone".to_string(), json!(40)),
            ("onboard_profiles".into(), json!(profile)),
            ("report_rate".into(), json!(1000)),
            ("auto_off".into(), json!(30)),
            ("color".into(), json!("#ff8000")),
            ("sensitivity".into(), Value::Null),
        ]),
    }
}

/// The lines of `show`'s output for one setting: its own line and the
/// indented ones under it.
fn setting<'a>(shown: &'a str, label: &str) -> Vec<&'a str> {
    let mut lines = shown
        .lines()
        .skip_while(|l| !l.trim_start().starts_with(label));
    let first = lines
        .next()
        .unwrap_or_else(|| panic!("{label} not in:\n{shown}"));
    let indent = first.len() - first.trim_start().len();
    std::iter::once(first)
        .chain(lines.take_while(|l| l.len() - l.trim_start().len() > indent))
        .collect()
}

#[test]
fn show_starts_with_the_device() {
    let shown = show(&snapshot(0));
    let head: Vec<&str> = shown.lines().take(3).collect();
    assert!(
        head[0].contains("Demo mouse") && head[0].contains("demo:mouse"),
        "{shown}"
    );
    assert!(
        head[1].contains("online") && head[1].contains("73%"),
        "{shown}"
    );
    assert!(shown.contains("Connection: Lightspeed receiver"), "{shown}");
}

#[test]
fn show_groups_settings_in_a_fixed_order() {
    let shown = show(&snapshot(0));
    let at = |text: &str| {
        shown
            .find(text)
            .unwrap_or_else(|| panic!("{text:?} not in:\n{shown}"))
    };
    assert!(at("Performance\n") < at("Onboard profiles"));
    assert!(
        at("Onboard profiles") < at("Report rate"),
        "the driver's order"
    );
    assert!(at("Report rate") < at("Presets"));
    assert!(at("Presets") < at("Audio\n"));
    assert!(at("Audio\n") < at("Sidetone"));
    assert!(at("Sidetone") < at("Lighting\n"));
    assert!(at("Lighting\n") < at("Power\n"));
    assert!(!shown.contains("Other\n"), "no empty groups");
}

#[test]
fn each_setting_shows_its_id_value_and_what_it_accepts() {
    let shown = show(&snapshot(0));
    let rate = setting(&shown, "Report rate");
    assert!(
        rate[0].contains("report_rate") && rate[0].contains("1000 Hz"),
        "{rate:?}"
    );
    assert!(
        rate.iter()
            .any(|l| l.contains("125 Hz") && l.contains("500 Hz")),
        "{rate:?}"
    );
    let timer = setting(&shown, "Inactive time");
    assert!(timer[0].contains("30 min"), "{timer:?}");
    assert!(
        timer
            .iter()
            .any(|l| l.contains("0 to 90 min") && l.contains("steps of 5")),
        "{timer:?}"
    );
    let presets = setting(&shown, "Presets");
    assert!(
        presets.iter().any(|l| l.contains("5")),
        "at most five: {presets:?}"
    );
    let color = setting(&shown, "Logo color");
    assert!(
        color
            .iter()
            .any(|l| l.contains("#rrggbb") && l.contains("off")),
        "{color:?}"
    );
    let profiles = setting(&shown, "Onboard profiles");
    assert!(
        profiles.iter().any(|l| l.contains("uses its own settings")),
        "the description: {profiles:?}"
    );
}

#[test]
fn notes_say_what_is_write_only_and_what_is_locked() {
    let unlocked = show(&snapshot(0));
    assert!(
        !setting(&unlocked, "Report rate")
            .iter()
            .any(|l| l.contains("locked"))
    );
    let locked = show(&snapshot(1));
    assert!(
        setting(&locked, "Report rate")
            .iter()
            .any(|l| l.contains("locked by onboard_profiles")),
        "{locked}"
    );
    let color = setting(&locked, "Logo color");
    assert!(color[0].contains("#ff8000"), "{color:?}");
    assert!(
        color.iter().any(|l| l.contains("write-only: last written")),
        "{color:?}"
    );
    let presets = setting(&locked, "Presets");
    assert!(presets[0].contains("never written"), "{presets:?}");
}

#[test]
fn an_action_has_no_value_to_note() {
    let mut snapshot = snapshot(0);
    snapshot
        .settings
        .push(SettingSpec::new("rainbow", "Rainbow", Kind::Action, Group::Lighting).write_only());
    let shown = show(&snapshot);
    let rainbow = setting(&shown, "Rainbow");
    assert!(
        !rainbow.iter().any(|l| l.contains("write-only")),
        "{rainbow:?}"
    );
}

fn wheel() -> SettingSpec {
    SettingSpec::new(
        "wheel_color",
        "Wheel color",
        Kind::Gradient,
        Group::Lighting,
    )
    .range(0, 30000, 1)
    .max_items(14)
    .write_only()
}

#[test]
fn a_gradient_shows_in_its_short_form_and_says_what_it_takes() {
    let mut snapshot = snapshot(0);
    snapshot.settings.push(wheel());
    snapshot.values.insert(
        "wheel_color".into(),
        json!({"duration": 1000, "stops": [[0, "#ff0000"], [50, "#0000ff"]]}),
    );
    let shown = show(&snapshot);
    let wheel = setting(&shown, "Wheel color");
    assert!(
        wheel[0].contains("1000ms 0%:#ff0000,50%:#0000ff"),
        "{wheel:?}"
    );
    let accepts = wheel.iter().find(|l| l.contains("accepts")).unwrap();
    for part in [
        "#rrggbb",
        "<ms>ms <position>%:",
        "1 to 14 stops",
        "0 to 30000 ms",
    ] {
        assert!(accepts.contains(part), "{part:?} in {accepts}");
    }
}

fn zone() -> SettingSpec {
    let form = vec![
        Choice(json!(0), "Default".into()),
        Choice(json!(1), "Sine".into()),
    ];
    SettingSpec::new("led_zone_1", "LEDs Primary", Kind::Effect, Group::Lighting).effects(vec![
        EffectSpec {
            value: json!(0),
            label: "Disabled".into(),
            params: vec![],
        },
        EffectSpec {
            value: json!(10),
            label: "Breathe".into(),
            params: vec![
                ParamSpec::color("color", "Color"),
                ParamSpec::range("period", "Period", 1000, 20000).default_value(json!(5000)),
                ParamSpec::choice("form", "Waveform", form),
            ],
        },
    ])
}

#[test]
fn an_effect_shows_in_its_short_form_and_lists_each_effect_it_takes() {
    let mut snapshot = snapshot(0);
    snapshot.settings.push(zone());
    snapshot.values.insert(
        "led_zone_1".into(),
        json!({"effect": 10, "color": "#00ff00", "period": 3000, "form": 1}),
    );
    let shown = show(&snapshot);
    let zone = setting(&shown, "LEDs Primary");
    assert!(
        zone[0].contains("Breathe color=#00ff00,period=3000,form=Sine"),
        "{zone:?}"
    );
    let accepts = zone.iter().position(|l| l.contains("accepts")).unwrap();
    assert!(
        zone[accepts].contains("<effect> <parameter>=<value>,"),
        "{zone:?}"
    );
    let disabled = zone
        .iter()
        .find(|l| l.trim_start().starts_with("Disabled"))
        .unwrap();
    assert!(disabled.contains("no parameters"), "{disabled}");
    let breathe = zone
        .iter()
        .find(|l| l.trim_start().starts_with("Breathe"))
        .unwrap();
    for part in [
        "color #rrggbb",
        "period 1000 to 20000, default 5000",
        "form one of Default, Sine",
    ] {
        assert!(breathe.contains(part), "{part:?} in {breathe}");
    }
}

#[test]
fn a_map_whose_keys_share_their_choices_says_so_once() {
    let mut snapshot = snapshot(0);
    snapshot.settings.push(
        SettingSpec::new("remap", "Remapping", Kind::ChoiceMap, Group::Input)
            .keys(vec![
                (json!(83), "Back".into()),
                (json!(86), "Forward".into()),
            ])
            .choices(vec![
                Choice(json!(56), "Left Click".into()),
                Choice(json!(58), "Mouse Back Button".into()),
            ]),
    );
    let shown = show(&snapshot);
    let remap = setting(&shown, "Remapping");
    let accepts = remap.iter().find(|l| l.contains("accepts")).unwrap();
    assert!(
        accepts.contains("each one of 56 (Left Click), 58 (Mouse Back Button)"),
        "{accepts}"
    );
}

#[test]
fn a_default_is_shown_but_never_as_the_value() {
    let mut snapshot = snapshot(0);
    snapshot
        .settings
        .push(wheel().default_value(json!("#00ff00")));
    snapshot.values.insert("wheel_color".into(), Value::Null);
    snapshot.settings[3] = snapshot.settings[3].clone().default_value(json!(10));
    let shown = show(&snapshot);
    let wheel = setting(&shown, "Wheel color");
    assert!(wheel[0].contains("never written"), "{wheel:?}");
    assert!(
        wheel.iter().any(|l| l.trim() == "default #00ff00"),
        "{wheel:?}"
    );
    let timer = setting(&shown, "Inactive time");
    assert!(
        timer[0].contains("30 min"),
        "the value, not the default: {timer:?}"
    );
    assert!(
        timer.iter().any(|l| l.trim() == "default 10 min"),
        "with its unit: {timer:?}"
    );
    assert!(
        !setting(&shown, "Report rate")
            .iter()
            .any(|l| l.contains("default")),
        "no default, no line"
    );
}
