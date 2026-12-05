// SPDX-License-Identifier: GPL-3.0-or-later
//! The demo driver: three made-up devices covering every setting kind but
//! text, locks, write-only settings and all three persistences.

use famulus_drivers::demo::{DEMO, VENDOR, interfaces};
use famulus_drivers::{Cx, DeviceDesc, Driver, DriverError, Session, SessionEvent};
use famulus_hid::NullTransport;
use famulus_model::{DeviceKind, HidInterface, Kind, Persistence};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};

struct Started {
    session: Box<dyn Session>,
    events: Vec<SessionEvent>,
}

fn start(interface: &HidInterface) -> Started {
    let mut session = DEMO.start(interface);
    let (mut events, mut unmatched) = (Vec::new(), VecDeque::new());
    session.start(&mut Cx::new(
        &mut NullTransport,
        &mut events,
        &mut unmatched,
    ));
    assert!(unmatched.is_empty());
    Started { session, events }
}

fn desc(events: &[SessionEvent]) -> DeviceDesc {
    match &events[0] {
        SessionEvent::Appeared(desc) => desc.clone(),
        other => panic!("the first event should be Appeared, not {other:?}"),
    }
}

fn all_descs() -> Vec<DeviceDesc> {
    interfaces()
        .iter()
        .map(|i| desc(&start(i).events))
        .collect()
}

fn with_cx<T>(f: impl FnOnce(&mut Cx) -> T) -> (T, Vec<SessionEvent>) {
    let (mut events, mut unmatched) = (Vec::new(), VecDeque::new());
    let out = f(&mut Cx::new(
        &mut NullTransport,
        &mut events,
        &mut unmatched,
    ));
    (out, events)
}

fn session(key: &str) -> Box<dyn Session> {
    let interface = interfaces()
        .into_iter()
        .find(|i| desc(&start(i).events).key == key)
        .unwrap();
    start(&interface).session
}

#[test]
fn the_demo_claims_its_three_pseudo_interfaces_and_nothing_real() {
    let pseudo = interfaces();
    assert_eq!(pseudo.len(), 3);
    assert!(
        pseudo
            .iter()
            .all(|i| i.vendor_id == VENDOR && DEMO.claims(i))
    );
    let ids: HashSet<&str> = pseudo.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids.len(), 3, "distinct interface ids");
    let mut logitech = pseudo[0].clone();
    logitech.vendor_id = 0x046d;
    assert!(!DEMO.claims(&logitech));
    assert_eq!(DEMO.name(), "demo");
}

#[test]
fn starting_reports_each_device_appeared_online_and_with_its_battery() {
    let expected = [
        (
            "mouse",
            "PRO X SUPERLIGHT (demo)",
            DeviceKind::Mouse,
            Some(73),
        ),
        (
            "headset",
            "Arctis Nova 7 (demo)",
            DeviceKind::Headset,
            Some(100),
        ),
        (
            "rival",
            "Rival 3 Wireless (demo)",
            DeviceKind::Mouse,
            Some(15),
        ),
    ];
    for (interface, (key, name, kind, level)) in interfaces().iter().zip(expected) {
        let events = start(interface).events;
        assert_eq!(events.len(), 3, "{events:?}");
        let desc = desc(&events);
        assert_eq!(
            (desc.key.as_str(), desc.name.as_str(), desc.kind),
            (key, name, kind)
        );
        let SessionEvent::Online {
            key: online,
            values,
        } = &events[1]
        else {
            panic!("then Online: {events:?}");
        };
        assert_eq!(online, key);
        let readable: HashSet<&str> = desc
            .settings
            .iter()
            .filter(|s| s.readable)
            .map(|s| s.id.as_str())
            .collect();
        let reported: HashSet<&str> = values.keys().map(String::as_str).collect();
        assert_eq!(
            reported, readable,
            "{key}: every readable setting, nothing else"
        );
        let SessionEvent::Battery { key: b, battery } = &events[2] else {
            panic!("then Battery: {events:?}");
        };
        assert_eq!(
            (b.as_str(), battery.as_ref().and_then(|b| b.level)),
            (key, level)
        );
    }
}

#[test]
fn every_value_the_demo_reports_is_valid_for_its_setting() {
    for interface in interfaces() {
        let events = start(&interface).events;
        let desc = desc(&events);
        let SessionEvent::Online { values, .. } = &events[1] else {
            panic!("{events:?}");
        };
        for (id, value) in values {
            let spec = desc.settings.iter().find(|s| &s.id == id).unwrap();
            assert_eq!(spec.validate(value).as_ref(), Ok(value), "{id}");
        }
    }
}

#[test]
fn the_demo_covers_every_kind_but_text_and_every_persistence() {
    let specs: Vec<_> = all_descs().into_iter().flat_map(|d| d.settings).collect();
    let kinds: HashSet<Kind> = specs.iter().map(|s| s.kind).collect();
    let all_but_text = [
        Kind::Toggle,
        Kind::Choice,
        Kind::Range,
        Kind::MultiRange,
        Kind::ChoiceMap,
        Kind::DpiPresets,
        Kind::Color,
        Kind::Action,
    ];
    assert_eq!(kinds, HashSet::from(all_but_text));
    let persistences: HashSet<Persistence> = specs.iter().map(|s| s.persistence).collect();
    assert_eq!(
        persistences,
        HashSet::from([Persistence::Volatile, Persistence::Flash, Persistence::Host])
    );
    assert!(specs.iter().any(|s| !s.readable), "write-only settings");
    assert!(
        specs.iter().any(|s| s.allow_off),
        "a colour that can be off"
    );
}

#[test]
fn the_mouse_lists_onboard_profiles_before_the_settings_it_locks() {
    let mouse = all_descs().into_iter().find(|d| d.key == "mouse").unwrap();
    let ids: Vec<&str> = mouse.settings.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        ["onboard_profiles", "dpi_extended", "report_rate", "hires"]
    );
    for locked in &mouse.settings[1..3] {
        assert_eq!(locked.locked_by.as_deref(), Some("onboard_profiles"));
        assert_eq!(locked.unlocked_values, [json!(0)]);
        assert_eq!(locked.persistence, Persistence::Host);
    }
    assert_eq!(mouse.settings[0].persistence, Persistence::Host);
    assert_eq!(mouse.settings[3].persistence, Persistence::Volatile);
}

#[test]
fn the_headset_settings_are_kept_by_the_device() {
    let headset = all_descs()
        .into_iter()
        .find(|d| d.key == "headset")
        .unwrap();
    assert!(
        headset
            .settings
            .iter()
            .all(|s| s.persistence == Persistence::Flash && s.readable)
    );
}

#[test]
fn the_rival_is_write_only_and_flash() {
    let rival = all_descs().into_iter().find(|d| d.key == "rival").unwrap();
    assert_eq!(rival.settings.len(), 5);
    assert!(
        rival
            .settings
            .iter()
            .all(|s| !s.readable && s.persistence == Persistence::Flash)
    );
}

#[test]
fn writes_are_kept_and_read_back() {
    let mut mouse = session("mouse");
    let (written, _) = with_cx(|cx| mouse.write(cx, "mouse", "report_rate", &json!(500)));
    assert_eq!(written, Ok(json!(500)));
    let (read, _) = with_cx(|cx| mouse.read(cx, "mouse", "report_rate"));
    assert_eq!(read, Ok(json!(500)));

    let dpi = json!([["X", 1600], ["Y", 800]]);
    with_cx(|cx| mouse.write(cx, "mouse", "dpi_extended", &dpi).unwrap());
    assert_eq!(
        with_cx(|cx| mouse.read(cx, "mouse", "dpi_extended")).0,
        Ok(dpi)
    );
    with_cx(|cx| mouse.write(cx, "mouse", "hires", &json!(false)).unwrap());
    assert_eq!(
        with_cx(|cx| mouse.read(cx, "mouse", "hires")).0,
        Ok(json!(false))
    );

    let mut headset = session("headset");
    let eq: Vec<Value> = (0..10)
        .map(|i| json!([i, if i == 0 { 3 } else { 0 }]))
        .collect();
    let eq = Value::Array(eq);
    assert_eq!(
        with_cx(|cx| headset.write(cx, "headset", "equalizer", &eq)).0,
        Ok(eq.clone())
    );
    assert_eq!(
        with_cx(|cx| headset.read(cx, "headset", "equalizer")).0,
        Ok(eq)
    );
    with_cx(|cx| {
        headset
            .write(cx, "headset", "sidetone", &json!(64))
            .unwrap()
    });
    assert_eq!(
        with_cx(|cx| headset.read(cx, "headset", "sidetone")).0,
        Ok(json!(64))
    );
}

#[test]
fn write_only_settings_accept_values_but_cannot_be_read() {
    let mut rival = session("rival");
    for (setting, value) in [
        ("sensitivity", json!([400, 800])),
        ("polling_rate", json!(500)),
        ("color", json!("#00ff7f")),
        ("reactive", Value::Null),
        ("rainbow", Value::Null),
    ] {
        let (written, events) = with_cx(|cx| rival.write(cx, "rival", setting, &value));
        assert_eq!(written, Ok(value), "{setting}");
        assert!(events.is_empty(), "the device reports nothing back");
        let (read, _) = with_cx(|cx| rival.read(cx, "rival", setting));
        assert!(
            matches!(read, Err(DriverError::Rejected(_))),
            "{setting}: {read:?}"
        );
    }
}

#[test]
fn probe_gives_the_device_definitions() {
    let mut mouse = session("mouse");
    let (report, _) = with_cx(|cx| mouse.probe(cx, "mouse"));
    assert_eq!(report["driver"], json!("demo"));
    assert_eq!(report["device"], json!("mouse"));
    assert_eq!(report["settings"].as_array().unwrap().len(), 4);
    assert_eq!(report["settings"][0]["id"], json!("onboard_profiles"));
}

#[test]
fn an_unknown_setting_is_rejected() {
    let mut mouse = session("mouse");
    let (result, _) = with_cx(|cx| mouse.write(cx, "mouse", "turbo", &json!(true)));
    assert!(matches!(result, Err(DriverError::Rejected(_))));
}
