// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use famulus_model::{Battery, BatteryState, DeviceInfo, DeviceKind, DeviceStatus, SupportLevel};

fn device(id: &str, name: &str) -> DeviceStatus {
    DeviceStatus {
        info: DeviceInfo {
            id: id.into(),
            name: name.into(),
            kind: DeviceKind::Mouse,
            driver: "demo".into(),
            support: SupportLevel::Verified,
            via: None,
        },
        online: true,
        battery: None,
    }
}

fn battery(level: u8, state: BatteryState) -> Battery {
    Battery {
        level: Some(level),
        state,
        voltage_mv: None,
    }
}

fn ids(view: &View) -> Vec<&str> {
    view.devices.iter().map(|d| d.info.id.as_str()).collect()
}

#[test]
fn it_starts_out_connecting() {
    let view = View::default();
    assert!(!view.connected);
    assert!(!view.can_retry, "no retry while the first attempt runs");
    assert_eq!(view.status, "Connecting to famulusd…");
}

#[test]
fn connecting_then_listing_fills_the_view() {
    let mut view = View::default();
    view.apply(Update::Connected {
        daemon: "famulusd".into(),
        version: "0.1.0-dev".into(),
    });
    view.apply(Update::Devices(vec![
        device("a", "One"),
        device("b", "Two"),
    ]));
    assert!(view.connected && !view.can_retry);
    assert_eq!(view.status, "Connected to famulusd 0.1.0-dev");
    assert_eq!(ids(&view), ["a", "b"]);
}

#[test]
fn events_add_replace_and_remove_by_id() {
    let mut view = View::default();
    view.apply(Update::Devices(vec![device("a", "One")]));
    view.apply(Update::Added(device("b", "Two")));
    // An event for something the list already had (it raced the list) replaces it.
    view.apply(Update::Added(device("a", "One again")));
    assert_eq!(ids(&view), ["a", "b"]);
    assert_eq!(view.devices[0].info.name, "One again");
    view.apply(Update::Removed("a".into()));
    view.apply(Update::Removed("never-there".into()));
    assert_eq!(ids(&view), ["b"]);
}

#[test]
fn online_and_battery_events_update_their_row() {
    let mut view = View::default();
    view.apply(Update::Devices(vec![
        device("a", "One"),
        device("b", "Two"),
    ]));
    view.apply(Update::Battery {
        device: "b".into(),
        battery: Some(battery(40, BatteryState::Charging)),
    });
    view.apply(Update::Online {
        device: "a".into(),
        online: false,
    });
    view.apply(Update::Online {
        device: "never-there".into(),
        online: true,
    });
    assert!(!view.devices[0].online);
    assert!(view.devices[1].online);
    assert_eq!(
        view.devices[1].battery,
        Some(battery(40, BatteryState::Charging))
    );
}

#[test]
fn going_offline_forgets_the_battery() {
    let mut view = View::default();
    let mut d = device("a", "One");
    d.battery = Some(battery(73, BatteryState::Discharging));
    view.apply(Update::Devices(vec![d]));
    view.apply(Update::Online {
        device: "a".into(),
        online: false,
    });
    assert_eq!(view.devices[0].battery, None, "never a stale battery level");
}

#[test]
fn losing_the_daemon_clears_the_list_and_offers_a_retry() {
    let mut view = View::default();
    view.apply(Update::Devices(vec![device("a", "One")]));
    view.apply(Update::Disconnected("famulusd isn't running".into()));
    assert!(!view.connected && view.can_retry);
    assert!(view.devices.is_empty());
    assert_eq!(view.status, "famulusd isn't running");
}

#[test]
fn retrying_goes_back_to_connecting() {
    let mut view = View::default();
    view.apply(Update::Disconnected("famulusd isn't running".into()));
    view.retrying();
    assert_eq!(view, View::default());
}

#[test]
fn rows_give_the_name_then_online_state_and_battery() {
    let mut d = device("demo:mouse", "PRO X SUPERLIGHT (demo)");
    d.battery = Some(battery(73, BatteryState::Discharging));
    assert_eq!(
        row_text(&d),
        (
            "PRO X SUPERLIGHT (demo)".into(),
            "Mouse · online · battery 73%".into()
        )
    );
    d.battery = Some(battery(40, BatteryState::Charging));
    assert_eq!(row_text(&d).1, "Mouse · online · battery 40% charging");
    d.battery = None;
    assert_eq!(row_text(&d).1, "Mouse · online");
    d.online = false;
    assert_eq!(row_text(&d).1, "Mouse · offline");
    d.info.kind = DeviceKind::Receiver;
    d.online = true;
    assert_eq!(row_text(&d).1, "Receiver · online");
}
