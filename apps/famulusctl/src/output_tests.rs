// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use famulus_ipc::Event;
use famulus_model::{Battery, BatteryState, DeviceInfo, DeviceKind, DeviceStatus, SupportLevel};
use serde_json::json;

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
