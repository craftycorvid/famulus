// SPDX-License-Identifier: GPL-3.0-or-later
//! The per-worker device manager, driven synchronously with a fake session
//! and a fake core: no threads.

use super::*;
use famulus_hid::NullTransport;
use famulus_hid::testing::FakeTransport;
use famulus_model::{
    BatteryState, Choice, DeviceKind, Group, Kind, Persistence, SettingSpec, SupportLevel,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const KEY: &str = "k";
const ID: &str = "fake:k";

/// What the fake device holds and does, shared with the test.
#[derive(Default)]
struct Device {
    values: Map<String, Value>,
    /// Every write that reached the session, in order.
    writes: Vec<(String, Value)>,
    reads: Vec<String>,
    /// Settings whose writes the device refuses, with the reason.
    reject: HashMap<String, String>,
    /// Settings whose values the driver finds invalid, with the reason.
    invalid: HashMap<String, String>,
    /// Whether a check finds the device awake.
    wakes: bool,
    /// The keys the session was asked to check, in order.
    checks: Vec<String>,
    /// Whether stopping has something to send ("save").
    pending_save: bool,
    stops: usize,
}

type Shared = Arc<Mutex<Device>>;

struct FakeSession {
    desc: DeviceDesc,
    device: Shared,
    /// Appears without settings, as a device whose discovery needs it awake,
    /// and is described when it wakes (or says "described").
    undiscovered: bool,
}

impl FakeSession {
    fn described(&mut self, cx: &mut Cx) {
        if std::mem::take(&mut self.undiscovered) {
            cx.emit(SessionEvent::Described(self.desc.clone()));
        }
    }
}

fn readable_values(desc: &DeviceDesc, device: &Device) -> Map<String, Value> {
    desc.settings
        .iter()
        .filter(|s| s.readable)
        .filter_map(|s| Some((s.id.clone(), device.values.get(&s.id)?.clone())))
        .collect()
}

impl Session for FakeSession {
    fn start(&mut self, cx: &mut Cx) {
        let mut desc = self.desc.clone();
        if self.undiscovered {
            desc.settings.clear();
            desc.details.clear();
        }
        cx.emit(SessionEvent::Appeared(desc));
    }

    fn read(&mut self, cx: &mut Cx, _key: &str, setting: &str) -> Result<Value, DriverError> {
        let mut device = self.device.lock().unwrap();
        device.reads.push(setting.into());
        if setting == "chatty" {
            // Waits for its answer; what else arrives is a notification.
            drop(device);
            let reply = cx
                .exchange(b"ask", std::time::Duration::from_millis(10), &|r| {
                    r.starts_with(b"answer")
                })
                .map_err(DriverError::from)?;
            return Ok(json!(String::from_utf8_lossy(&reply)));
        }
        Ok(device.values.get(setting).cloned().unwrap_or(Value::Null))
    }

    fn write(
        &mut self,
        _cx: &mut Cx,
        _key: &str,
        setting: &str,
        value: &Value,
    ) -> Result<Value, DriverError> {
        let mut device = self.device.lock().unwrap();
        device.writes.push((setting.into(), value.clone()));
        if let Some(reason) = device.reject.get(setting) {
            return Err(DriverError::Rejected(reason.clone()));
        }
        if let Some(reason) = device.invalid.get(setting) {
            return Err(DriverError::Invalid(reason.clone()));
        }
        device.values.insert(setting.into(), value.clone());
        Ok(value.clone())
    }

    fn probe(&mut self, _cx: &mut Cx, key: &str) -> Value {
        json!({"probed": key})
    }

    fn check(&mut self, cx: &mut Cx, key: &str) {
        let mut device = self.device.lock().unwrap();
        device.checks.push(key.into());
        if device.wakes {
            let values = readable_values(&self.desc, &device);
            drop(device);
            self.described(cx);
            cx.emit(SessionEvent::Online {
                key: key.into(),
                values,
            });
        }
    }

    fn stop(&mut self, cx: &mut Cx) {
        let mut device = self.device.lock().unwrap();
        device.stops += 1;
        if device.pending_save {
            cx.io.write(b"save").unwrap();
        }
    }

    /// Reports script what the "device" does by itself.
    fn report(&mut self, cx: &mut Cx, report: &[u8]) {
        let key = KEY.to_string();
        match report {
            b"online" => {
                let values = readable_values(&self.desc, &self.device.lock().unwrap());
                cx.emit(SessionEvent::Online { key, values });
            }
            b"offline" => cx.emit(SessionEvent::Offline { key }),
            b"battery" => cx.emit(SessionEvent::Battery {
                key,
                battery: Some(battery()),
            }),
            b"dpi-button" => {
                self.device
                    .lock()
                    .unwrap()
                    .values
                    .insert("dpi".into(), json!(3200));
                cx.emit(SessionEvent::SettingChanged {
                    key,
                    setting: "dpi".into(),
                    value: json!(3200),
                });
            }
            b"gone" => cx.emit(SessionEvent::Gone { key }),
            b"described" => self.described(cx),
            _ => {}
        }
    }
}

fn battery() -> Battery {
    Battery {
        level: Some(50),
        state: BatteryState::Discharging,
        voltage_mv: None,
    }
}

/// The fake core: ids are `fake:<key>`, stored values are what the test set.
#[derive(Default)]
struct FakeCore {
    stored: Map<String, Value>,
    appeared: Vec<String>,
    reports: Vec<Report>,
}

impl Link for FakeCore {
    fn appeared(&mut self, desc: &DeviceDesc) -> Assigned {
        self.appeared.push(desc.key.clone());
        Assigned {
            info: DeviceInfo {
                id: format!("fake:{}", desc.key),
                name: desc.name.clone(),
                kind: desc.kind,
                driver: "fake".into(),
                support: desc.support,
                via: None,
            },
            stored: self.stored.clone(),
        }
    }

    fn send(&mut self, report: Report) {
        self.reports.push(report);
    }
}

impl FakeCore {
    fn take(&mut self) -> Vec<Report> {
        std::mem::take(&mut self.reports)
    }

    fn events(&mut self) -> Vec<Event> {
        self.take()
            .into_iter()
            .filter_map(|r| match r {
                Report::Event(e) => Some(e),
                _ => None,
            })
            .collect()
    }
}

fn host(spec: SettingSpec) -> SettingSpec {
    spec.persistence(Persistence::Host)
}

/// A mouse with a lock (profiles locks dpi and rate), every persistence, and
/// write-only settings.
fn mouse() -> DeviceDesc {
    let choices = |values: &[i64]| -> Vec<Choice> {
        values
            .iter()
            .map(|v| Choice(json!(v), format!("{v} Hz")))
            .collect()
    };
    DeviceDesc {
        key: KEY.into(),
        name: "Fake mouse".into(),
        kind: DeviceKind::Mouse,
        support: SupportLevel::Untested,
        via: None,
        connection: None,
        details: vec![("Serial".into(), "1234".into())],
        settings: vec![
            host(
                SettingSpec::new(
                    "profiles",
                    "Onboard profiles",
                    Kind::Choice,
                    Group::Performance,
                )
                .choices(vec![
                    Choice(json!(0), "Disabled".into()),
                    Choice(json!(1), "Profile 1".into()),
                ]),
            ),
            host(
                SettingSpec::new("dpi", "DPI", Kind::Range, Group::Performance)
                    .range(100, 25600, 100)
                    .locked_by("profiles", vec![json!(0)]),
            ),
            host(
                SettingSpec::new("rate", "Report rate", Kind::Choice, Group::Performance)
                    .choices(choices(&[125, 500, 1000]))
                    .locked_by("profiles", vec![json!(0)]),
            ),
            SettingSpec::new("sidetone", "Sidetone", Kind::Range, Group::Audio)
                .range(0, 100, 1)
                .persistence(Persistence::Flash),
            SettingSpec::new("smooth", "Smoothing", Kind::Toggle, Group::Input),
            SettingSpec::new("color", "Logo colour", Kind::Color, Group::Lighting)
                .write_only()
                .persistence(Persistence::Flash),
            host(
                SettingSpec::new(
                    "presets",
                    "DPI presets",
                    Kind::DpiPresets,
                    Group::Performance,
                )
                .range(100, 18000, 100)
                .max_items(5)
                .write_only(),
            ),
            SettingSpec::new("rainbow", "Rainbow", Kind::Action, Group::Lighting).write_only(),
            SettingSpec::new("chatty", "Chatty", Kind::Text, Group::Other),
        ],
    }
}

fn device_with(values: Value) -> Shared {
    let Value::Object(values) = values else {
        panic!("values are an object")
    };
    Arc::new(Mutex::new(Device {
        values,
        ..Device::default()
    }))
}

fn usual_device() -> Shared {
    device_with(json!({
        "profiles": 0, "dpi": 800, "rate": 1000, "sidetone": 40, "smooth": true, "chatty": "hi"
    }))
}

struct Rig {
    runtime: Runtime,
    core: FakeCore,
    device: Shared,
}

impl Rig {
    /// Started, with the device appeared but not yet online.
    fn new(device: Shared, stored: Value) -> Rig {
        Rig::started(device, stored, false)
    }

    /// Started, with the device appeared without settings: not yet discovered.
    fn undiscovered(device: Shared, stored: Value) -> Rig {
        Rig::started(device, stored, true)
    }

    fn started(device: Shared, stored: Value, undiscovered: bool) -> Rig {
        let Value::Object(stored) = stored else {
            panic!("stored values are an object")
        };
        let session = FakeSession {
            desc: mouse(),
            device: device.clone(),
            undiscovered,
        };
        let mut rig = Rig {
            runtime: Runtime::new(Box::new(session)),
            core: FakeCore {
                stored,
                ..FakeCore::default()
            },
            device,
        };
        rig.runtime.start(&mut NullTransport, &mut rig.core);
        assert_eq!(rig.core.appeared, [KEY]);
        rig
    }

    fn online(device: Shared, stored: Value) -> Rig {
        let mut rig = Rig::new(device, stored);
        rig.say(b"online");
        rig.core.take();
        rig.device.lock().unwrap().writes.clear();
        rig
    }

    /// The device does something by itself.
    fn say(&mut self, report: &[u8]) {
        self.runtime
            .report(&mut NullTransport, &mut self.core, report);
    }

    fn ask(&mut self, op: Op) -> Result<Value, RpcError> {
        self.ask_device(ID, op)
    }

    fn ask_device(&mut self, device: &str, op: Op) -> Result<Value, RpcError> {
        self.runtime
            .request(&mut NullTransport, &mut self.core, 7, device, op);
        let replies: Vec<_> = self
            .core
            .reports
            .iter()
            .filter_map(|r| match r {
                Report::Reply { request, result } => Some((*request, result.clone())),
                _ => None,
            })
            .collect();
        self.core
            .reports
            .retain(|r| !matches!(r, Report::Reply { .. }));
        assert_eq!(replies.len(), 1, "one reply: {replies:?}");
        assert_eq!(replies[0].0, 7, "the reply names its request");
        replies[0].1.clone()
    }

    fn write(&mut self, setting: &str, value: Value) -> Result<Value, RpcError> {
        self.ask(Op::Write {
            setting: setting.into(),
            value,
        })
    }

    fn snapshot(&mut self) -> Snapshot {
        serde_json::from_value(self.ask(Op::Snapshot).unwrap()).unwrap()
    }

    fn writes(&self) -> Vec<(String, Value)> {
        self.device.lock().unwrap().writes.clone()
    }
}

fn changed(setting: &str, value: Value) -> Event {
    Event::SettingChanged {
        device: ID.into(),
        setting: setting.into(),
        value,
    }
}

fn online_event(online: bool) -> Event {
    Event::DeviceOnline {
        device: ID.into(),
        online,
    }
}

// Online state

#[test]
fn a_device_is_offline_until_its_session_says_so() {
    let mut rig = Rig::new(usual_device(), json!({}));
    let snapshot = rig.snapshot();
    assert!(!snapshot.status.online);
    assert_eq!(snapshot.status.info.id, ID);
    assert_eq!(
        rig.write("smooth", json!(false)).unwrap_err().code,
        codes::OFFLINE
    );
    assert_eq!(
        rig.ask(Op::Read {
            setting: "dpi".into()
        })
        .unwrap_err()
        .code,
        codes::OFFLINE
    );
    assert!(rig.writes().is_empty());

    rig.say(b"online");
    assert_eq!(rig.core.events(), [online_event(true)]);
    assert!(rig.snapshot().status.online);
    assert_eq!(rig.write("smooth", json!(false)), Ok(json!(false)));
}

#[test]
fn coming_online_reapplies_stored_host_values_in_setting_order_then_says_online() {
    let mut rig = Rig::new(
        usual_device(),
        json!({"rate": 500, "dpi": 1600, "sidetone": 10, "presets": [400, 800]}),
    );
    rig.say(b"online");
    assert_eq!(
        rig.writes(),
        [
            ("dpi".into(), json!(1600)),
            ("rate".into(), json!(500)),
            ("presets".into(), json!([400, 800])),
        ],
        "host values in the driver's order; flash values aren't re-applied"
    );
    assert_eq!(
        rig.core.events(),
        [
            changed("dpi", json!(1600)),
            changed("rate", json!(500)),
            changed("presets", json!([400, 800])),
            online_event(true),
        ],
        "device.online comes after the re-apply"
    );
    let values = rig.snapshot().values;
    assert_eq!(values["dpi"], json!(1600));
    assert_eq!(values["rate"], json!(500));
}

#[test]
fn reapplying_skips_what_the_device_already_reports() {
    let mut rig = Rig::new(usual_device(), json!({"rate": 1000, "dpi": 800}));
    rig.say(b"online");
    assert!(rig.writes().is_empty(), "{:?}", rig.writes());
    assert_eq!(rig.core.events(), [online_event(true)]);
}

#[test]
fn reapplying_skips_locked_settings() {
    let device = usual_device();
    device
        .lock()
        .unwrap()
        .values
        .insert("profiles".into(), json!(1));
    let mut rig = Rig::new(device, json!({"dpi": 1600, "rate": 500}));
    rig.say(b"online");
    assert!(rig.writes().is_empty(), "{:?}", rig.writes());
    assert_eq!(rig.core.events(), [online_event(true)]);
}

#[test]
fn reapplying_a_lock_owner_first_unlocks_what_follows() {
    let device = usual_device();
    device
        .lock()
        .unwrap()
        .values
        .insert("profiles".into(), json!(1));
    let mut rig = Rig::new(device, json!({"profiles": 0, "dpi": 1600}));
    rig.say(b"online");
    assert_eq!(
        rig.writes(),
        [("profiles".into(), json!(0)), ("dpi".into(), json!(1600))]
    );
}

#[test]
fn a_failed_reapply_keeps_the_stored_value_and_the_device_still_comes_online() {
    let device = usual_device();
    device
        .lock()
        .unwrap()
        .reject
        .insert("dpi".into(), "busy".into());
    let mut rig = Rig::new(device, json!({"dpi": 1600, "rate": 500}));
    rig.say(b"online");
    assert_eq!(
        rig.core.events(),
        [changed("rate", json!(500)), online_event(true)]
    );
    assert!(
        !rig.core
            .reports
            .iter()
            .any(|r| matches!(r, Report::Store { .. })),
        "the store isn't touched"
    );
    // Next time it comes online, it's tried again.
    rig.device.lock().unwrap().reject.clear();
    rig.device.lock().unwrap().writes.clear();
    rig.say(b"offline");
    rig.say(b"online");
    assert_eq!(rig.writes(), [("dpi".into(), json!(1600))]);
}

#[test]
fn a_stored_value_that_no_longer_fits_its_setting_is_not_reapplied() {
    let mut rig = Rig::new(usual_device(), json!({"dpi": 99999}));
    rig.say(b"online");
    assert!(rig.writes().is_empty());
}

#[test]
fn battery_is_null_while_offline() {
    let mut rig = Rig::new(usual_device(), json!({}));
    rig.say(b"battery");
    assert_eq!(rig.snapshot().status.battery, None, "not online yet");
    assert!(rig.core.events().is_empty());

    rig.say(b"online");
    rig.say(b"battery");
    assert_eq!(rig.snapshot().status.battery, Some(battery()));
    assert_eq!(
        rig.core.events(),
        [
            online_event(true),
            Event::BatteryChanged {
                device: ID.into(),
                battery: Some(battery())
            }
        ]
    );

    rig.say(b"offline");
    assert_eq!(rig.core.events(), [online_event(false)]);
    let snapshot = rig.snapshot();
    assert!(!snapshot.status.online);
    assert_eq!(snapshot.status.battery, None);
}

// Writes

/// One test per validation rule: the value is refused with -32012 and its
/// reason, and never reaches the driver.
macro_rules! invalid_values_never_reach_the_driver {
    ($($name:ident: $setting:literal = $value:expr;)*) => {$(
        #[test]
        fn $name() {
            let mut rig = Rig::online(usual_device(), json!({}));
            let err = rig.write($setting, $value).unwrap_err();
            assert_eq!(err.code, codes::INVALID_VALUE, "{err:?}");
            let reason = err.data.as_ref().and_then(Value::as_str).unwrap_or_default();
            assert!(!reason.is_empty(), "the reason is in data: {err:?}");
            assert!(rig.writes().is_empty(), "{:?}", rig.writes());
            assert!(rig.core.events().is_empty());
        }
    )*};
}

invalid_values_never_reach_the_driver! {
    invalid_toggle: "smooth" = json!("yes");
    invalid_choice: "rate" = json!(333);
    invalid_range: "sidetone" = json!(101);
    invalid_range_step: "dpi" = json!(850);
    invalid_dpi_presets: "presets" = json!([400, 800, 1600, 3200, 6400, 12800]);
    invalid_color: "color" = json!("orange");
    invalid_color_off: "color" = Value::Null;
    invalid_action: "rainbow" = json!(true);
    invalid_text: "chatty" = json!(42);
}

#[test]
fn invalid_maps_never_reach_the_driver() {
    let multi = SettingSpec::new("eq", "EQ", Kind::MultiRange, Group::Audio)
        .range(-12, 12, 1)
        .keys(vec![(json!(0), "32".into()), (json!(1), "64".into())]);
    let map = SettingSpec::new("xy", "DPI", Kind::ChoiceMap, Group::Performance)
        .keys(vec![(json!("X"), "X".into())])
        .key_choices(vec![(json!("X"), vec![Choice(json!(800), "800".into())])]);
    let device = usual_device();
    let session = FakeSession {
        desc: DeviceDesc {
            settings: vec![multi, map],
            ..mouse()
        },
        device: device.clone(),
        undiscovered: false,
    };
    let mut rig = Rig {
        runtime: Runtime::new(Box::new(session)),
        core: FakeCore::default(),
        device,
    };
    rig.runtime.start(&mut NullTransport, &mut rig.core);
    rig.say(b"online");
    for (setting, value) in [("eq", json!([[0, 0]])), ("xy", json!([["X", 900]]))] {
        let err = rig.write(setting, value).unwrap_err();
        assert_eq!(err.code, codes::INVALID_VALUE, "{setting}");
    }
    assert!(rig.writes().is_empty());
    assert_eq!(
        rig.write("eq", json!([[1, 3], [0, -3]])),
        Ok(json!([[0, -3], [1, 3]]))
    );
}

#[test]
fn a_locked_write_is_refused_with_the_lock() {
    let device = usual_device();
    device
        .lock()
        .unwrap()
        .values
        .insert("profiles".into(), json!(1));
    let mut rig = Rig::online(device, json!({}));
    let err = rig.write("dpi", json!(1600)).unwrap_err();
    assert_eq!(err.code, codes::LOCKED);
    assert_eq!(err.data, Some(json!({"locked_by": "profiles", "value": 1})));
    assert!(err.message.contains("Onboard profiles"), "{}", err.message);
    assert!(rig.writes().is_empty());

    // Turning the profiles off unlocks it.
    rig.write("profiles", json!(0)).unwrap();
    assert_eq!(rig.write("dpi", json!(1600)), Ok(json!(1600)));
}

#[test]
fn a_value_the_device_rejects_is_not_stored() {
    let device = usual_device();
    device
        .lock()
        .unwrap()
        .reject
        .insert("rate".into(), "not now".into());
    let mut rig = Rig::online(device, json!({}));
    let err = rig.write("rate", json!(500)).unwrap_err();
    assert_eq!(err.code, codes::DEVICE_ERROR);
    assert_eq!(err.data, Some(json!("not now")));
    assert!(rig.core.take().is_empty(), "no store, no setting.changed");
    assert_eq!(rig.snapshot().values["rate"], json!(1000), "unchanged");
}

#[test]
fn accepted_values_are_stored_by_persistence_and_readability() {
    let mut rig = Rig::online(usual_device(), json!({}));
    let cases = [
        ("rate", json!(500), true),           // host
        ("sidetone", json!(10), false),       // flash
        ("smooth", json!(false), false),      // volatile
        ("color", json!("#FF0000"), true),    // write-only flash
        ("presets", json!([400, 800]), true), // write-only host
        ("rainbow", Value::Null, false),      // an action has nothing to keep
    ];
    for (setting, value, stored) in cases {
        let accepted = rig.write(setting, value).unwrap();
        let reports = rig.core.take();
        let stores: Vec<&Report> = reports
            .iter()
            .filter(|r| matches!(r, Report::Store { .. }))
            .collect();
        if stored {
            assert_eq!(
                stores,
                [&Report::Store {
                    device: ID.into(),
                    name: "Fake mouse".into(),
                    setting: setting.into(),
                    value: accepted.clone(),
                }],
                "{setting}"
            );
        } else {
            assert!(stores.is_empty(), "{setting}: {stores:?}");
        }
        assert!(
            reports.contains(&Report::Event(changed(setting, accepted))),
            "{setting}: setting.changed follows every accepted write: {reports:?}"
        );
    }
    assert_eq!(
        rig.snapshot().values["color"],
        json!("#ff0000"),
        "normalized before the driver saw it"
    );
}

#[test]
fn changes_the_device_reports_itself_emit_setting_changed() {
    let mut rig = Rig::online(usual_device(), json!({}));
    rig.say(b"dpi-button");
    assert_eq!(
        rig.core.take(),
        [Report::Event(changed("dpi", json!(3200)))]
    );
    assert_eq!(rig.snapshot().values["dpi"], json!(3200));
}

#[test]
fn write_only_settings_show_their_last_written_value_without_device_traffic() {
    let mut rig = Rig::online(usual_device(), json!({"color": "#00ff00"}));
    assert_eq!(rig.snapshot().values["color"], json!("#00ff00"));
    assert_eq!(
        rig.snapshot().values["presets"],
        Value::Null,
        "never written"
    );
    let read = rig.ask(Op::Read {
        setting: "color".into(),
    });
    assert_eq!(read, Ok(json!("#00ff00")));
    assert!(rig.device.lock().unwrap().reads.is_empty());
}

#[test]
fn reads_go_to_the_device_and_refresh_the_cache() {
    let mut rig = Rig::online(usual_device(), json!({}));
    rig.device
        .lock()
        .unwrap()
        .values
        .insert("sidetone".into(), json!(77));
    assert_eq!(
        rig.ask(Op::Read {
            setting: "sidetone".into()
        }),
        Ok(json!(77))
    );
    assert_eq!(rig.device.lock().unwrap().reads, ["sidetone"]);
    assert_eq!(rig.snapshot().values["sidetone"], json!(77));
    assert_eq!(rig.core.events(), [changed("sidetone", json!(77))]);
}

#[test]
fn a_snapshot_has_everything_about_the_device() {
    let mut rig = Rig::online(usual_device(), json!({}));
    rig.say(b"battery");
    let snapshot = rig.snapshot();
    assert_eq!(snapshot.status.info.name, "Fake mouse");
    assert_eq!(snapshot.status.battery, Some(battery()));
    assert_eq!(
        snapshot.details,
        [("Serial".to_string(), "1234".to_string())]
    );
    assert_eq!(snapshot.settings, mouse().settings);
    let ids: Vec<&String> = snapshot.values.keys().collect();
    assert_eq!(
        ids.len(),
        mouse().settings.len(),
        "a value for every setting"
    );
    assert_eq!(snapshot.values["dpi"], json!(800));
}

#[test]
fn unknown_devices_and_settings_are_refused() {
    let mut rig = Rig::online(usual_device(), json!({}));
    assert_eq!(
        rig.ask_device("fake:nope", Op::Snapshot).unwrap_err().code,
        codes::UNKNOWN_DEVICE
    );
    assert_eq!(
        rig.write("turbo", json!(true)).unwrap_err().code,
        codes::UNKNOWN_SETTING
    );
    assert_eq!(
        rig.ask(Op::Read {
            setting: "turbo".into()
        })
        .unwrap_err()
        .code,
        codes::UNKNOWN_SETTING
    );
}

#[test]
fn probe_is_the_driver_report() {
    let mut rig = Rig::new(usual_device(), json!({}));
    assert_eq!(
        rig.ask(Op::Probe),
        Ok(json!({"probed": KEY})),
        "even offline"
    );
}

#[test]
fn reports_nobody_waited_for_reach_the_session_after_the_call() {
    let mut rig = Rig::online(usual_device(), json!({}));
    let mut io = FakeTransport::new().expect(b"ask", &[b"dpi-button", b"answer!"]);
    rig.runtime.request(
        &mut io,
        &mut rig.core,
        7,
        ID,
        Op::Read {
            setting: "chatty".into(),
        },
    );
    io.assert_done();
    let reports = rig.core.take();
    assert!(reports.contains(&Report::Reply {
        request: 7,
        result: Ok(json!("answer!"))
    }));
    assert!(
        reports.contains(&Report::Event(changed("dpi", json!(3200)))),
        "the notification was handled: {reports:?}"
    );
}

#[test]
fn a_device_the_session_reports_gone_is_removed() {
    let mut rig = Rig::online(usual_device(), json!({}));
    rig.say(b"gone");
    assert_eq!(
        rig.core.events(),
        [Event::DeviceRemoved { device: ID.into() }]
    );
    assert_eq!(
        rig.ask(Op::Snapshot).unwrap_err().code,
        codes::UNKNOWN_DEVICE
    );
}

#[test]
fn stopping_reports_every_device_gone() {
    let mut rig = Rig::online(usual_device(), json!({}));
    rig.runtime.stop(&mut NullTransport, &mut rig.core);
    assert_eq!(
        rig.core.events(),
        [Event::DeviceRemoved { device: ID.into() }]
    );
}

#[test]
fn a_session_without_timers_asks_for_none() {
    let rig = Rig::online(usual_device(), json!({}));
    assert_eq!(rig.runtime.next_timer(), None);
}

// Before an offline refusal

#[test]
fn a_request_to_an_offline_device_lets_its_session_check_first() {
    let device = usual_device();
    device.lock().unwrap().wakes = true;
    let mut rig = Rig::new(device, json!({}));
    assert_eq!(rig.write("rate", json!(500)), Ok(json!(500)));
    assert_eq!(rig.device.lock().unwrap().checks, [KEY]);
    let events = rig.core.events();
    assert_eq!(
        events,
        [online_event(true), changed("rate", json!(500))],
        "online first, then the write"
    );
}

#[test]
fn an_offline_device_that_stays_offline_is_still_refused() {
    let mut rig = Rig::new(usual_device(), json!({}));
    let err = rig.write("rate", json!(500)).unwrap_err();
    assert_eq!(err.code, codes::OFFLINE);
    let err = rig
        .ask(Op::Read {
            setting: "sidetone".into(),
        })
        .unwrap_err();
    assert_eq!(err.code, codes::OFFLINE);
    assert_eq!(
        rig.device.lock().unwrap().checks,
        [KEY, KEY],
        "checked each time"
    );
    assert!(rig.writes().is_empty());
    assert!(rig.core.events().is_empty());
}

#[test]
fn an_online_device_is_not_checked() {
    let mut rig = Rig::online(usual_device(), json!({}));
    rig.write("rate", json!(500)).unwrap();
    assert!(rig.device.lock().unwrap().checks.is_empty());
}

#[test]
fn a_value_the_driver_finds_invalid_is_refused_with_32012_and_not_stored() {
    let device = usual_device();
    device
        .lock()
        .unwrap()
        .invalid
        .insert("color".into(), "too short for 3 stops".into());
    let mut rig = Rig::online(device, json!({}));
    let err = rig.write("color", json!("#ff0000")).unwrap_err();
    assert_eq!(err.code, codes::INVALID_VALUE, "{err:?}");
    assert_eq!(err.data, Some(json!("too short for 3 stops")));
    assert!(rig.core.take().is_empty(), "no store, no setting.changed");
    assert_eq!(rig.snapshot().values["color"], Value::Null);
}

// Described again, once discovery finds the settings

#[test]
fn a_device_described_again_gets_its_settings_and_its_stored_write_only_values() {
    let mut rig = Rig::undiscovered(usual_device(), json!({"color": "#123456", "rate": 125}));
    let before = rig.snapshot();
    assert!(before.settings.is_empty(), "{before:?}");
    assert!(before.values.is_empty());

    rig.say(b"described");
    let after = rig.snapshot();
    assert_eq!(after.settings, mouse().settings);
    assert_eq!(after.details, mouse().details);
    assert_eq!(after.status.info, before.status.info, "the same device");
    assert!(!after.status.online, "described isn't online");
    assert_eq!(
        after.values["color"],
        json!("#123456"),
        "a stored write-only value shows as last written"
    );
    assert_eq!(
        after.values["rate"],
        Value::Null,
        "a readable one waits for the device"
    );
    assert_eq!(rig.core.appeared, [KEY], "the core isn't asked again");
    assert!(rig.core.take().is_empty(), "nothing to tell clients");
    assert!(rig.writes().is_empty());
}

#[test]
fn a_device_described_on_waking_reapplies_its_stored_values() {
    let mut rig = Rig::undiscovered(usual_device(), json!({"rate": 125}));
    rig.say(b"described");
    rig.say(b"online");
    assert_eq!(rig.writes(), [("rate".to_string(), json!(125))]);
    assert_eq!(
        rig.core.events(),
        [changed("rate", json!(125)), online_event(true)]
    );
}

#[test]
fn a_setting_an_offline_device_does_not_have_yet_is_refused_as_offline() {
    let mut rig = Rig::undiscovered(usual_device(), json!({}));
    let err = rig.write("rate", json!(500)).unwrap_err();
    assert_eq!(err.code, codes::OFFLINE, "{err:?}");
    let err = rig
        .ask(Op::Read {
            setting: "sidetone".into(),
        })
        .unwrap_err();
    assert_eq!(err.code, codes::OFFLINE, "{err:?}");
    assert_eq!(
        rig.device.lock().unwrap().checks,
        [KEY, KEY],
        "after a last look each time"
    );
    assert!(rig.writes().is_empty());
}

#[test]
fn a_device_that_wakes_on_the_last_look_takes_a_setting_it_did_not_have() {
    let device = usual_device();
    device.lock().unwrap().wakes = true;
    let mut rig = Rig::undiscovered(device, json!({}));
    assert_eq!(rig.write("rate", json!(500)), Ok(json!(500)));
    assert_eq!(rig.writes(), [("rate".to_string(), json!(500))]);
    assert_eq!(
        rig.core.events(),
        [online_event(true), changed("rate", json!(500))]
    );
}

#[test]
fn a_device_online_after_the_last_look_without_the_setting_says_it_is_unknown() {
    let device = usual_device();
    device.lock().unwrap().wakes = true;
    let mut rig = Rig::undiscovered(device, json!({}));
    let err = rig.write("turbo", json!(true)).unwrap_err();
    assert_eq!(err.code, codes::UNKNOWN_SETTING, "{err:?}");
    assert_eq!(rig.device.lock().unwrap().checks, [KEY]);
}

#[test]
fn a_described_device_offline_is_checked_before_an_unknown_setting_too() {
    // Known settings or not, an offline device can't say which it has.
    let mut rig = Rig::new(usual_device(), json!({}));
    let err = rig.write("turbo", json!(true)).unwrap_err();
    assert_eq!(err.code, codes::OFFLINE, "{err:?}");
    assert_eq!(rig.device.lock().unwrap().checks, [KEY]);
}

// Stopping

#[test]
fn stopping_lets_the_session_finish_with_its_transport() {
    let device = usual_device();
    device.lock().unwrap().pending_save = true;
    let mut rig = Rig::online(device, json!({}));
    let mut io = FakeTransport::new().expect(b"save", &[]);
    rig.runtime.stop(&mut io, &mut rig.core);
    io.assert_done();
    assert_eq!(rig.device.lock().unwrap().stops, 1);
    assert_eq!(
        rig.core.events(),
        [Event::DeviceRemoved { device: ID.into() }]
    );
}

// Values stored through another connection

#[test]
fn a_value_stored_elsewhere_shows_as_last_written() {
    let mut rig = Rig::online(usual_device(), json!({}));
    rig.runtime.stored(ID, "color", json!("#123456"));
    assert_eq!(rig.snapshot().values["color"], json!("#123456"));
    assert_eq!(
        rig.ask(Op::Read {
            setting: "color".into()
        }),
        Ok(json!("#123456"))
    );
    assert!(
        rig.core.take().is_empty(),
        "nothing to tell the core: it told us"
    );
    assert!(rig.writes().is_empty(), "nothing sent to the device");
}

#[test]
fn a_host_value_stored_elsewhere_is_reapplied_next_time() {
    let mut rig = Rig::online(usual_device(), json!({}));
    rig.runtime.stored(ID, "rate", json!(125));
    assert_eq!(
        rig.snapshot().values["rate"],
        json!(1000),
        "a readable value is what the device says"
    );
    rig.say(b"offline");
    rig.say(b"online");
    assert_eq!(rig.writes(), [("rate".to_string(), json!(125))]);
}

#[test]
fn a_value_stored_for_an_unknown_device_is_ignored() {
    let mut rig = Rig::online(usual_device(), json!({}));
    rig.runtime.stored("fake:other", "color", json!("#123456"));
    assert_eq!(rig.snapshot().values["color"], Value::Null);
}
