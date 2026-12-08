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

// ---- Device pages (spec m2-ui-shell, criteria 3-9) ----

use crate::session::{ReqError, Request};
use famulus_ipc::{RpcError, codes};
use famulus_model::{Choice, Group, Kind, Persistence, SettingSpec, Snapshot};
use serde_json::{Value, json};

fn hz(values: &[i64]) -> Vec<Choice> {
    values
        .iter()
        .map(|v| Choice(json!(v), format!("{v} Hz")))
        .collect()
}

/// A device with a lock owner and the settings it locks, on two tabs, plus
/// one of each simple kind, a write-only setting never written, and a colour.
fn settings() -> Vec<SettingSpec> {
    let unlocked = vec![json!(0)];
    vec![
        SettingSpec::new(
            "onboard",
            "Onboard profiles",
            Kind::Choice,
            Group::Performance,
        )
        .choices(vec![
            Choice(json!(0), "Disabled".into()),
            Choice(json!(1), "Profile 1".into()),
        ])
        .persistence(Persistence::Host),
        SettingSpec::new("dpi", "Sensitivity", Kind::ChoiceMap, Group::Performance)
            .keys(vec![(json!("X"), "X".into()), (json!("Y"), "Y".into())])
            .choices(vec![
                Choice(json!(800), "800".into()),
                Choice(json!(1600), "1600".into()),
            ])
            .locked_by("onboard", unlocked.clone())
            .persistence(Persistence::Host),
        SettingSpec::new("rate", "Report rate", Kind::Choice, Group::Performance)
            .choices(hz(&[500, 1000]))
            .locked_by("onboard", unlocked.clone())
            .persistence(Persistence::Host),
        SettingSpec::new("snap", "Angle snapping", Kind::Toggle, Group::Performance)
            .write_only()
            .locked_by("onboard", unlocked.clone())
            .persistence(Persistence::Flash),
        SettingSpec::new("poll", "Polling rate", Kind::Choice, Group::Performance)
            .description("Set polling rate (Hz)")
            .choices(hz(&[500, 1000]))
            .write_only()
            .persistence(Persistence::Flash)
            .default_value(json!(1000)),
        SettingSpec::new("sidetone", "Sidetone", Kind::Range, Group::Audio)
            .range(0, 128, 2)
            .unit(" %")
            .persistence(Persistence::Flash),
        SettingSpec::new("color", "Logo colour", Kind::Color, Group::Lighting)
            .write_only()
            .persistence(Persistence::Flash),
        SettingSpec::new("led", "Logo light", Kind::Toggle, Group::Lighting)
            .locked_by("onboard", unlocked)
            .persistence(Persistence::Flash),
        SettingSpec::new("rainbow", "Rainbow", Kind::Action, Group::Lighting).write_only(),
        SettingSpec::new("hires", "High resolution", Kind::Toggle, Group::Input),
        SettingSpec::new("name", "Name", Kind::Text, Group::Other).persistence(Persistence::Flash),
    ]
}

fn values() -> serde_json::Map<String, Value> {
    let Value::Object(values) = json!({
        "onboard": 1,
        "dpi": [["X", 800], ["Y", 800]],
        "rate": 1000,
        "snap": null,
        "poll": null,
        "sidetone": 40,
        "color": "#ff0000",
        "led": true,
        "rainbow": null,
        "hires": true,
        "name": "desk",
    }) else {
        unreachable!()
    };
    values
}

fn snapshot(id: &str, settings: Vec<SettingSpec>) -> Snapshot {
    Snapshot {
        status: device(id, "Mouse M"),
        details: vec![("Firmware".into(), "1.2".into())],
        settings,
        values: values(),
    }
}

/// A connected view showing device `m`, its snapshot taken.
fn shown() -> View {
    let mut view = View::default();
    view.apply(Update::Devices(vec![
        device("m", "Mouse M"),
        device("h", "Headset H"),
    ]));
    view.apply(Update::Snapshot {
        device: "m".into(),
        result: Ok(snapshot("m", settings())),
    });
    view
}

fn row(view: &View, id: &str) -> Row {
    let tab = view
        .page
        .as_ref()
        .unwrap()
        .tab_of(id)
        .expect("a setting of the page");
    let mut view = view.clone();
    view.select_tab(tab);
    view.rows()
        .into_iter()
        .find(|r| r.id == id)
        .expect("the row in its tab")
}

fn write(setting: &str, value: Value, seq: u64) -> Request {
    Request::Write {
        device: "m".into(),
        setting: setting.into(),
        value,
        seq,
    }
}

fn rpc(code: i64, message: &str, data: Option<Value>) -> ReqError {
    let error = RpcError::new(code, message);
    ReqError::Rpc(match data {
        Some(data) => error.with_data(data),
        None => error,
    })
}

#[test]
fn the_first_device_is_shown_once_listed() {
    let mut view = View::default();
    let asked = view.apply(Update::Devices(vec![
        device("m", "Mouse M"),
        device("h", "H"),
    ]));
    assert_eq!(view.selected.as_deref(), Some("m"));
    assert_eq!(asked, [Request::Snapshot { device: "m".into() }]);
}

#[test]
fn tabs_are_the_devices_groups_in_order_and_rows_keep_the_drivers_order() {
    let view = shown();
    let labels: Vec<&str> = view.tabs().iter().map(|g| g.label()).collect();
    assert_eq!(
        labels,
        [
            "Performance",
            "Audio",
            "Lighting",
            "Buttons & Scrolling",
            "Other"
        ]
    );
    assert_eq!(
        view.tab(),
        Some(Group::Performance),
        "the first tab at first"
    );
    let ids: Vec<String> = view.rows().into_iter().map(|r| r.id).collect();
    assert_eq!(ids, ["onboard", "dpi", "rate", "snap", "poll"]);
}

#[test]
fn a_device_with_one_group_has_no_tab_bar() {
    let mut view = View::default();
    view.apply(Update::Devices(vec![device("h", "Headset H")]));
    let audio = vec![SettingSpec::new(
        "sidetone",
        "Sidetone",
        Kind::Range,
        Group::Audio,
    )];
    view.apply(Update::Snapshot {
        device: "h".into(),
        result: Ok(snapshot("h", audio)),
    });
    assert!(view.tabs().is_empty());
    assert_eq!(view.tab(), Some(Group::Audio));
    assert_eq!(view.rows().len(), 1);
}

#[test]
fn each_device_keeps_its_tab_while_the_window_is_open() {
    let mut view = shown();
    view.select_tab(Group::Lighting);
    assert_eq!(view.select("h"), [Request::Snapshot { device: "h".into() }]);
    assert_eq!(view.select("m"), [Request::Snapshot { device: "m".into() }]);
    view.apply(Update::Snapshot {
        device: "m".into(),
        result: Ok(snapshot("m", settings())),
    });
    assert_eq!(view.tab(), Some(Group::Lighting));
}

#[test]
fn simple_kinds_get_their_controls_and_compound_ones_their_value_text() {
    let view = shown();
    assert_eq!(
        row(&view, "onboard").control,
        Control::Choice {
            labels: vec!["Disabled".into(), "Profile 1".into()],
            index: Some(1)
        }
    );
    assert_eq!(
        row(&view, "sidetone").control,
        Control::Range {
            minimum: 0,
            maximum: 128,
            step: 2,
            value: Some(40),
            unit: " %".into()
        }
    );
    assert_eq!(row(&view, "hires").control, Control::Toggle(Some(true)));
    assert_eq!(row(&view, "name").control, Control::Text("desk".into()));
    assert_eq!(row(&view, "rainbow").control, Control::Action);
    assert_eq!(
        row(&view, "dpi").control,
        Control::Summary {
            text: "X=800,Y=800".into(),
            swatch: None
        }
    );
    assert_eq!(
        row(&view, "color").control,
        Control::Summary {
            text: "#ff0000".into(),
            swatch: Some("#ff0000".into())
        }
    );
    assert_eq!(row(&view, "poll").description, "Set polling rate (Hz)");
}

#[test]
fn a_write_shows_at_once_and_settles_with_the_devices_answer() {
    let mut view = shown();
    assert_eq!(
        view.edit("sidetone", json!(64)),
        [write("sidetone", json!(64), 1)]
    );
    let pending = row(&view, "sidetone");
    assert!(pending.pending && pending.enabled);
    assert_eq!(
        pending.control,
        Control::Range {
            minimum: 0,
            maximum: 128,
            step: 2,
            value: Some(64),
            unit: " %".into()
        }
    );
    // The device rounds it.
    view.apply(Update::WriteDone {
        device: "m".into(),
        setting: "sidetone".into(),
        seq: 1,
        result: Ok(json!(62)),
    });
    let settled = row(&view, "sidetone");
    assert!(!settled.pending);
    assert!(matches!(
        settled.control,
        Control::Range {
            value: Some(62),
            ..
        }
    ));
}

#[test]
fn a_failed_write_puts_the_known_value_back_with_the_reason() {
    let mut view = shown();
    view.edit("hires", json!(false));
    view.apply(Update::WriteDone {
        device: "m".into(),
        setting: "hires".into(),
        seq: 1,
        result: Err(rpc(
            codes::DEVICE_ERROR,
            "rejected",
            Some(json!("HID++ error 5")),
        )),
    });
    let failed = row(&view, "hires");
    assert_eq!(failed.control, Control::Toggle(Some(true)));
    assert!(!failed.pending);
    assert_eq!(
        failed.error.as_deref(),
        Some("The device refused it: HID++ error 5")
    );
    // The next accepted write clears it.
    view.edit("hires", json!(false));
    view.apply(Update::WriteDone {
        device: "m".into(),
        setting: "hires".into(),
        seq: 2,
        result: Ok(json!(false)),
    });
    assert_eq!(row(&view, "hires").error, None);
}

#[test]
fn errors_read_as_the_table_says() {
    let view = shown();
    let page = view.page.as_ref().unwrap();
    let text = |e: ReqError| page.error_text(&e, "Mouse M");
    assert_eq!(
        text(rpc(
            codes::INVALID_VALUE,
            "bad",
            Some(json!("not one of the choices"))
        )),
        "Not a valid value: not one of the choices"
    );
    assert_eq!(
        text(rpc(
            codes::LOCKED,
            "locked",
            Some(json!({"locked_by": "onboard", "value": 1}))
        )),
        "Locked by Onboard profiles (Profile 1)"
    );
    assert_eq!(
        text(rpc(codes::OFFLINE, "offline", None)),
        "Mouse M is offline"
    );
    assert_eq!(
        text(rpc(codes::DEVICE_ERROR, "the device said no", None)),
        "The device refused it: the device said no"
    );
    assert_eq!(
        text(rpc(codes::TIMEOUT, "timeout", None)),
        "The device didn't answer within 10 s"
    );
    assert_eq!(
        text(rpc(codes::UNKNOWN_SETTING, "no such setting", None)),
        "no such setting"
    );
}

#[test]
fn only_the_reply_to_the_latest_write_settles_a_row() {
    let mut view = shown();
    view.edit("sidetone", json!(10));
    view.edit("sidetone", json!(20));
    // The first write's error is dropped, and its row stays pending.
    view.apply(Update::WriteDone {
        device: "m".into(),
        setting: "sidetone".into(),
        seq: 1,
        result: Err(rpc(codes::TIMEOUT, "timeout", None)),
    });
    let still = row(&view, "sidetone");
    assert!(still.pending);
    assert_eq!(still.error, None);
    assert!(matches!(
        still.control,
        Control::Range {
            value: Some(20),
            ..
        }
    ));
    // A change reported meanwhile doesn't move the control either.
    view.apply(Update::SettingChanged {
        device: "m".into(),
        setting: "sidetone".into(),
        value: json!(30),
    });
    assert!(matches!(
        row(&view, "sidetone").control,
        Control::Range {
            value: Some(20),
            ..
        }
    ));
    // The latest write fails: back to the last known value, 30.
    view.apply(Update::WriteDone {
        device: "m".into(),
        setting: "sidetone".into(),
        seq: 2,
        result: Err(rpc(codes::TIMEOUT, "timeout", None)),
    });
    let failed = row(&view, "sidetone");
    assert!(matches!(
        failed.control,
        Control::Range {
            value: Some(30),
            ..
        }
    ));
    assert_eq!(
        failed.error.as_deref(),
        Some("The device didn't answer within 10 s")
    );
}

#[test]
fn an_earlier_writes_accepted_value_moves_only_the_known_value() {
    let mut view = shown();
    view.edit("sidetone", json!(10));
    view.edit("sidetone", json!(20));
    view.apply(Update::WriteDone {
        device: "m".into(),
        setting: "sidetone".into(),
        seq: 1,
        result: Ok(json!(10)),
    });
    assert!(matches!(
        row(&view, "sidetone").control,
        Control::Range {
            value: Some(20),
            ..
        }
    ));
    view.apply(Update::WriteDone {
        device: "m".into(),
        setting: "sidetone".into(),
        seq: 2,
        result: Err(rpc(codes::TIMEOUT, "timeout", None)),
    });
    assert!(matches!(
        row(&view, "sidetone").control,
        Control::Range {
            value: Some(10),
            ..
        }
    ));
}

#[test]
fn a_locked_row_is_disabled_and_says_what_locks_it() {
    let view = shown();
    let rate = row(&view, "rate");
    assert!(!rate.enabled);
    assert!(
        rate.notes
            .contains(&"Locked by Onboard profiles while it's Profile 1".to_string()),
        "{:?}",
        rate.notes
    );
    let led = row(&view, "led");
    assert!(!led.enabled);
    assert!(
        led.notes.contains(
            &"Locked by Onboard profiles while it's Profile 1 (on the Performance tab)".to_string()
        ),
        "{:?}",
        led.notes
    );
    assert!(row(&view, "onboard").enabled);
    assert!(
        view.clone().edit("rate", json!(500)).is_empty(),
        "no write to a locked row"
    );
}

/// famulusd tells every subscriber, the writer included, before it replies.
#[test]
fn an_unlock_announced_before_the_reply_reads_the_unlocked_settings_once() {
    let mut view = shown();
    view.edit("onboard", json!(0));
    let mut asked = view.apply(Update::SettingChanged {
        device: "m".into(),
        setting: "onboard".into(),
        value: json!(0),
    });
    asked.extend(view.apply(Update::WriteDone {
        device: "m".into(),
        setting: "onboard".into(),
        seq: 1,
        result: Ok(json!(0)),
    }));
    let read = |setting: &str| Request::Read {
        device: "m".into(),
        setting: setting.into(),
    };
    assert_eq!(asked, [read("dpi"), read("rate"), read("led")]);
}

#[test]
fn an_unlock_by_another_client_reads_the_unlocked_settings() {
    let mut view = shown();
    let asked = view.apply(Update::SettingChanged {
        device: "m".into(),
        setting: "onboard".into(),
        value: json!(0),
    });
    let read = |setting: &str| Request::Read {
        device: "m".into(),
        setting: setting.into(),
    };
    assert_eq!(asked, [read("dpi"), read("rate"), read("led")]);
    assert!(row(&view, "dpi").enabled);
}

#[test]
fn unlocking_enables_the_rows_and_reads_the_readable_ones_again() {
    let mut view = shown();
    assert_eq!(
        view.edit("onboard", json!(0)),
        [write("onboard", json!(0), 1)]
    );
    let reads = view.apply(Update::WriteDone {
        device: "m".into(),
        setting: "onboard".into(),
        seq: 1,
        result: Ok(json!(0)),
    });
    let read = |setting: &str| Request::Read {
        device: "m".into(),
        setting: setting.into(),
    };
    assert_eq!(
        reads,
        [read("dpi"), read("rate"), read("led")],
        "not snap: write-only"
    );
    for id in ["dpi", "rate", "snap", "led"] {
        let unlocked = row(&view, id);
        assert!(unlocked.enabled, "{id}");
        assert!(
            !unlocked.notes.iter().any(|n| n.starts_with("Locked")),
            "{id}"
        );
    }
    view.apply(Update::ReadDone {
        device: "m".into(),
        setting: "rate".into(),
        result: Ok(json!(500)),
    });
    assert_eq!(
        row(&view, "rate").control,
        Control::Choice {
            labels: vec!["500 Hz".into(), "1000 Hz".into()],
            index: Some(0)
        }
    );
}

#[test]
fn notes_say_what_is_written_where_and_what_was_never_set() {
    let mut view = shown();
    let poll = row(&view, "poll");
    assert_eq!(
        poll.control,
        Control::Choice {
            labels: vec!["500 Hz".into(), "1000 Hz".into()],
            index: None
        },
        "never written: no value, and never the default"
    );
    assert_eq!(
        poll.notes,
        ["Not set by Famulus", "Device default: 1000 Hz"]
    );
    assert_eq!(
        row(&view, "color").notes,
        ["This device can't report this setting; this is the last value Famulus wrote."]
    );
    assert_eq!(
        row(&view, "onboard").notes,
        ["Famulus sets this again whenever the device reconnects."]
    );
    assert_eq!(
        row(&view, "hires").notes,
        ["The device forgets this when it's switched off."]
    );
    assert!(
        row(&view, "sidetone").notes.is_empty(),
        "flash says nothing"
    );
    assert!(
        row(&view, "rainbow").notes.is_empty(),
        "an action has no value to note"
    );
    view.edit("poll", json!(500));
    view.apply(Update::WriteDone {
        device: "m".into(),
        setting: "poll".into(),
        seq: 1,
        result: Ok(json!(500)),
    });
    assert_eq!(
        row(&view, "poll").notes,
        ["This device can't report this setting; this is the last value Famulus wrote."]
    );
}

#[test]
fn offline_disables_every_control_and_online_takes_a_new_snapshot() {
    let mut view = shown();
    view.apply(Update::Online {
        device: "m".into(),
        online: false,
    });
    for tab in view.page.as_ref().unwrap().groups() {
        view.select_tab(tab);
        assert!(view.rows().iter().all(|r| !r.enabled), "{tab:?}");
    }
    assert_eq!(
        row(&view, "sidetone").control,
        shown_control(&shown(), "sidetone")
    );
    assert!(view.clone().edit("hires", json!(false)).is_empty());
    let asked = view.apply(Update::Online {
        device: "m".into(),
        online: true,
    });
    assert_eq!(asked, [Request::Snapshot { device: "m".into() }]);
    assert!(row(&view, "hires").enabled);
}

fn shown_control(view: &View, id: &str) -> Control {
    row(view, id).control
}

#[test]
fn removing_the_shown_device_shows_the_first_remaining_one() {
    let mut view = shown();
    let asked = view.apply(Update::Removed("m".into()));
    assert_eq!(view.selected.as_deref(), Some("h"));
    assert_eq!(asked, [Request::Snapshot { device: "h".into() }]);
    assert!(view.apply(Update::Removed("h".into())).is_empty());
    assert_eq!(view.selected, None);
    assert!(view.page.is_none());
}

#[test]
fn a_disconnect_clears_the_page_and_a_reconnect_shows_the_first_device() {
    let mut view = shown();
    view.select("h");
    view.apply(Update::Disconnected("famulusd stopped".into()));
    assert!(view.devices.is_empty() && view.page.is_none() && view.selected.is_none());
    assert!(view.can_retry);
    let asked = view.apply(Update::Devices(vec![
        device("m", "Mouse M"),
        device("h", "H"),
    ]));
    assert_eq!(asked, [Request::Snapshot { device: "m".into() }]);
}

#[test]
fn the_header_names_the_device_its_link_and_its_support() {
    let mut view = shown();
    let mut via = device("r", "Lightspeed receiver");
    via.info.kind = DeviceKind::Receiver;
    let mut reported = device("m", "Mouse M");
    reported.info.via = Some("r".into());
    reported.info.support = SupportLevel::Reported;
    reported.battery = Some(battery(40, BatteryState::Charging));
    view.apply(Update::Added(via));
    view.apply(Update::Added(reported));
    let header = view.header().unwrap();
    assert_eq!(header.name, "Mouse M");
    assert_eq!(header.detail, "Mouse · via Lightspeed receiver");
    assert!(header.online);
    assert_eq!(header.battery.as_deref(), Some("40% charging"));
    assert_eq!(header.support, Some("Reported to work"));
    assert_eq!(
        header.details,
        [("Firmware".to_string(), "1.2".to_string())]
    );
}

#[test]
fn a_controls_input_becomes_the_settings_value() {
    let view = shown();
    assert_eq!(
        view.input_value("hires", Input::Toggle(false)),
        Some(json!(false))
    );
    assert_eq!(view.input_value("rate", Input::Choice(0)), Some(json!(500)));
    assert_eq!(
        view.input_value("rate", Input::Choice(2)),
        None,
        "no third choice"
    );
    assert_eq!(
        view.input_value("name", Input::Text("den".into())),
        Some(json!("den"))
    );
    assert_eq!(
        view.input_value("rainbow", Input::Action),
        Some(Value::Null)
    );
    assert_eq!(view.input_value("nothing", Input::Action), None);
}

#[test]
fn a_slider_lands_on_the_ranges_step_within_its_bounds() {
    let view = shown();
    // Sidetone is 0..=128 by 2.
    assert_eq!(
        view.input_value("sidetone", Input::Range(63.2)),
        Some(json!(64))
    );
    assert_eq!(
        view.input_value("sidetone", Input::Range(62.9)),
        Some(json!(62))
    );
    assert_eq!(
        view.input_value("sidetone", Input::Range(-5.0)),
        Some(json!(0))
    );
    assert_eq!(
        view.input_value("sidetone", Input::Range(500.0)),
        Some(json!(128))
    );
}
