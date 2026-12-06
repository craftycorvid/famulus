// SPDX-License-Identifier: GPL-3.0-or-later
//! Golden vectors (m1-logitech criterion 5): what Solaar 1.1.20 sends and
//! makes of the answers, recorded by tools/golden/solaar.py. The driver must
//! send the same requests, in the same order, and make the same of them.
//! One test per group.

use famulus_devicedb::logitech::ReceiverFamily;
use famulus_drivers::logitech::battery::{self, Event};
use famulus_drivers::logitech::channel::{Channel, Feature, FeatureTable};
use famulus_drivers::logitech::discovery::{self, FirmwareKind};
use famulus_drivers::logitech::hidpp::{self, Error};
use famulus_drivers::logitech::notify;
use famulus_drivers::logitech::receiver::{self, Link};
use famulus_drivers::logitech::settings::solaar::{CLASSES, Status};
use famulus_drivers::logitech::settings::{self, Setting};
use famulus_hid::from_hex;
use famulus_model::{Battery, BatteryState, Kind};
use serde_json::Value;
use std::collections::VecDeque;

const GOLDEN: &str = include_str!("golden/solaar-1.1.20.json");

fn golden() -> Value {
    serde_json::from_str(GOLDEN).expect("the golden file is JSON")
}

/// Specs with each table of shared choices they name in its place.
fn with_tables(specs: &Value) -> Value {
    let mut specs = specs.clone();
    for spec in specs.as_array_mut().into_iter().flatten() {
        if let Some(name) = spec["choices"]["table"].as_str() {
            spec["choices"] = golden()["choice_tables"][name].clone();
        }
    }
    specs
}

/// The computer's name, as the golden tool gave it to Solaar.
fn host_name() -> String {
    golden()["host_name"].as_str().unwrap().to_string()
}

fn group(name: &str) -> Vec<Value> {
    golden()[name]
        .as_array()
        .unwrap_or_else(|| panic!("no group {name}"))
        .clone()
}

fn hex16(text: &str) -> u16 {
    u16::from_str_radix(text, 16).unwrap_or_else(|_| panic!("{text:?} isn't hex"))
}

fn hex8(text: &str) -> u8 {
    u8::from_str_radix(text, 16).unwrap_or_else(|_| panic!("{text:?} isn't hex"))
}

/// A request: a feature call by feature ID and function, or a register by
/// sub-ID and address.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    Feature(u16, u8),
    Register(u8, u8),
}

/// One recorded request and what answered it.
#[derive(Debug)]
struct Exchange {
    target: Target,
    params: Vec<u8>,
    answer: Result<Vec<u8>, Error>,
    /// Sent, and not waited for.
    no_reply: bool,
}

impl Exchange {
    fn parse(value: &Value) -> Exchange {
        let target = match value["feature"].as_str() {
            Some(feature) => {
                Target::Feature(hex16(feature), value["function"].as_u64().unwrap() as u8)
            }
            None => Target::Register(
                hex8(value["sub_id"].as_str().unwrap()),
                hex8(value["address"].as_str().unwrap()),
            ),
        };
        let no_reply = value["no_reply"] == true;
        let answer = match (&value["reply"], &value["error"]) {
            _ if no_reply => Ok(Vec::new()),
            (Value::String(reply), _) => Ok(from_hex(reply).unwrap()),
            (_, Value::Number(code)) => {
                let code = code.as_u64().unwrap() as u8;
                Err(match target {
                    Target::Feature(..) => Error::Refused(hidpp::hidpp20_error(code)),
                    Target::Register(..) => hidpp::hidpp10_error(code),
                })
            }
            _ => panic!("an exchange without a reply or an error: {value}"),
        };
        Exchange {
            target,
            params: from_hex(value["params"].as_str().unwrap()).unwrap(),
            answer,
            no_reply,
        }
    }
}

/// A device that answers from a vector's exchanges, in order, and fails the
/// test on any other request.
struct Script {
    case: String,
    exchanges: VecDeque<Exchange>,
    table: FeatureTable,
}

impl Script {
    fn new(vector: &Value) -> Script {
        Script {
            case: vector["case"].as_str().unwrap_or("?").to_string(),
            exchanges: vector["exchanges"]
                .as_array()
                .unwrap()
                .iter()
                .map(Exchange::parse)
                .collect(),
            table: FeatureTable::new(),
        }
    }

    /// One phase of a vector: its exchanges, against a device with `table`.
    fn of(case: &str, exchanges: &Value, table: &FeatureTable) -> Script {
        Script {
            case: case.to_string(),
            exchanges: exchanges
                .as_array()
                .unwrap_or_else(|| panic!("{case}: no exchanges"))
                .iter()
                .map(Exchange::parse)
                .collect(),
            table: table.clone(),
        }
    }

    #[track_caller]
    fn assert_done(&self) {
        assert!(
            self.exchanges.is_empty(),
            "{}: Solaar also sent {:?}",
            self.case,
            self.exchanges
        );
    }
}

impl Script {
    fn answer(&mut self, target: Target, params: &[u8]) -> Result<Vec<u8>, Error> {
        let next = self.next(target, params);
        assert!(
            !next.no_reply,
            "{}: Solaar didn't wait for a reply",
            self.case
        );
        next.answer
    }

    fn next(&mut self, target: Target, params: &[u8]) -> Exchange {
        let Some(next) = self.exchanges.pop_front() else {
            panic!(
                "{}: sent {target:?} ({}) after Solaar was done",
                self.case,
                famulus_hid::to_hex(params)
            )
        };
        assert_eq!(
            (&next.target, famulus_hid::to_hex(&next.params)),
            (&target, famulus_hid::to_hex(params)),
            "{}: the request differs from Solaar's",
            self.case
        );
        next
    }
}

impl Channel for Script {
    fn feature(&mut self, feature: u16, function: u8, params: &[u8]) -> Result<Vec<u8>, Error> {
        self.answer(Target::Feature(feature, function), params)
    }

    fn send(&mut self, feature: u16, function: u8, params: &[u8]) -> Result<(), Error> {
        let next = self.next(Target::Feature(feature, function), params);
        assert!(next.no_reply, "{}: Solaar waited for a reply", self.case);
        Ok(())
    }

    fn register(&mut self, sub_id: u8, address: u8, params: &[u8]) -> Result<Vec<u8>, Error> {
        self.answer(Target::Register(sub_id, address), params)
    }

    fn table(&self) -> &FeatureTable {
        &self.table
    }

    fn table_mut(&mut self) -> &mut FeatureTable {
        &mut self.table
    }

    /// The golden tool's devices are all paired behind a receiver.
    fn wireless(&self) -> bool {
        true
    }
}

fn firmware_kind(kind: FirmwareKind) -> &'static str {
    match kind {
        FirmwareKind::Firmware => "firmware",
        FirmwareKind::Bootloader => "bootloader",
        FirmwareKind::Hardware => "hardware",
        FirmwareKind::Other => "other",
    }
}

#[test]
fn discovery_reads_the_table_name_kind_and_firmware_as_solaar_does() {
    let vectors = group("discovery");
    assert!(vectors.len() >= 4);
    for vector in vectors {
        let mut script = Script::new(&vector);
        let case = script.case.clone();
        discovery::feature_table(&mut script).unwrap_or_else(|e| panic!("{case}: {e:?}"));
        let table: Vec<Value> = script
            .table()
            .iter()
            .map(|f| serde_json::json!([format!("{:04x}", f.id), f.index, f.flags, f.version]))
            .collect();
        assert_eq!(Value::from(table), vector["features"], "{case}");
        let name = discovery::name(&mut script).unwrap();
        assert_eq!(serde_json::json!(name), vector["name"], "{case}");
        let kind = discovery::kind(&mut script).unwrap();
        assert_eq!(serde_json::json!(kind), vector["kind"], "{case}");
        let firmware: Vec<Value> = discovery::firmware(&mut script)
            .unwrap()
            .iter()
            .map(|f| {
                serde_json::json!([
                    firmware_kind(f.kind),
                    f.name,
                    f.version,
                    f.extras.as_deref().map(famulus_hid::to_hex)
                ])
            })
            .collect();
        assert_eq!(Value::from(firmware), vector["firmware"], "{case}");
        script.assert_done();
    }
}

fn family(name: &str) -> ReceiverFamily {
    match name {
        "unifying" => ReceiverFamily::Unifying,
        "bolt" => ReceiverFamily::Bolt,
        "lightspeed" => ReceiverFamily::Lightspeed,
        "nano" => ReceiverFamily::Nano,
        "27mhz" => ReceiverFamily::Mhz27,
        other => panic!("no family {other}"),
    }
}

#[test]
fn receivers_start_as_solaar_starts_them() {
    let vectors = group("receivers");
    let mut families: Vec<String> = Vec::new();
    for vector in vectors {
        let mut script = Script::new(&vector);
        let case = script.case.clone();
        let name = vector["family"].as_str().unwrap();
        families.push(name.to_string());
        let described: Vec<u16> = vector["described"]
            .as_array()
            .unwrap()
            .iter()
            .map(|w| hex16(w.as_str().unwrap()))
            .collect();
        let product_max = vector["product_max_devices"].as_u64().map(|m| m as u8);
        let started = receiver::start(&mut script, family(name), product_max, &|w| {
            described.contains(&w)
        })
        .unwrap_or_else(|e| panic!("{case}: {e:?}"));
        assert_eq!(
            serde_json::json!(started.max_devices),
            vector["max_devices"],
            "{case}"
        );
        assert_eq!(serde_json::json!(started.flags), vector["flags"], "{case}");
        let paired: Vec<Value> = started
            .paired
            .iter()
            .map(|p| serde_json::json!([p.slot, format!("{:04x}", p.wpid), p.kind, p.codename]))
            .collect();
        assert_eq!(Value::from(paired), vector["paired"], "{case}");
        script.assert_done();
    }
    families.sort();
    families.dedup();
    assert_eq!(
        families,
        ["27mhz", "bolt", "lightspeed", "nano", "unifying"],
        "every family has a vector"
    );
}

#[test]
fn connection_notifications_read_as_solaar_reads_them() {
    let vectors = group("connections");
    assert!(vectors.len() >= 15);
    for vector in vectors {
        let mut script = Script::new(&vector);
        let case = script.case.clone();
        let report = from_hex(vector["report"].as_str().unwrap()).unwrap();
        let event = receiver::connection(&mut script, &report)
            .unwrap_or_else(|e| panic!("{case}: {e:?}"))
            .map(|c| {
                let link = match c.link {
                    Link::Up => "up",
                    Link::Down => "down",
                    Link::Unpaired => "unpaired",
                };
                let mut event = serde_json::json!({"slot": c.slot, "link": link});
                if let Some(wpid) = c.wpid {
                    event["wpid"] = format!("{wpid:04x}").into();
                    event["kind"] = serde_json::json!(c.kind);
                }
                event
            });
        assert_eq!(serde_json::json!(event), vector["event"], "{case}");
        script.assert_done();
    }
}

#[test]
fn receiver_firmware_reads_as_solaar_reads_it() {
    for vector in group("receiver_firmware") {
        let mut script = Script::new(&vector);
        let case = script.case.clone();
        let firmware: Vec<Value> = discovery::register_firmware(&mut script)
            .unwrap_or_else(|e| panic!("{case}: {e:?}"))
            .iter()
            .map(|f| {
                serde_json::json!([
                    firmware_kind(f.kind),
                    f.name,
                    f.version,
                    f.extras.as_deref().map(famulus_hid::to_hex)
                ])
            })
            .collect();
        assert_eq!(Value::from(firmware), vector["firmware"], "{case}");
        script.assert_done();
    }
}

/// A vector's feature table, as discovery would have found it.
fn table_of(vector: &Value) -> FeatureTable {
    let mut table = FeatureTable::new();
    for f in vector["features"].as_array().unwrap() {
        table.insert(Feature {
            id: hex16(f[0].as_str().unwrap()),
            index: f[1].as_u64().unwrap() as u8,
            flags: f[2].as_u64().unwrap() as u8,
            version: f[3].as_u64().unwrap() as u8,
        });
    }
    table
}

fn battery_json(battery: &Option<Battery>) -> Value {
    match battery {
        None => Value::Null,
        Some(b) => serde_json::json!({
            "level": b.level,
            "state": match b.state {
                BatteryState::Unknown => "unknown",
                BatteryState::Discharging => "discharging",
                BatteryState::Charging => "charging",
                BatteryState::Full => "full",
            },
            "voltage_mv": b.voltage_mv,
        }),
    }
}

fn battery_from(value: &Value) -> Battery {
    Battery {
        level: value["level"].as_u64().map(|l| l as u8),
        state: match value["state"].as_str().unwrap() {
            "discharging" => BatteryState::Discharging,
            "charging" => BatteryState::Charging,
            "full" => BatteryState::Full,
            _ => BatteryState::Unknown,
        },
        voltage_mv: value["voltage_mv"].as_u64().map(|v| v as u32),
    }
}

#[test]
fn battery_reads_as_solaar_reads_it() {
    let vectors = group("battery");
    let mut sources = Vec::new();
    for vector in vectors {
        let mut script = Script::new(&vector);
        let case = script.case.clone();
        script.table = table_of(&vector);
        let hidpp10 = vector["protocol"] == "1.0";
        let mut registers: Vec<u16> = vector["registers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r.as_u64().unwrap() as u16)
            .collect();
        if !hidpp10 && let Some(source) = battery::source(&script.table) {
            sources.push(format!("{source:04x}"));
        }
        if hidpp10 {
            sources.extend(registers.iter().map(|r| format!("register {r:02x}")));
        }
        let battery = match battery::read(&mut script, hidpp10, &mut registers) {
            Ok(reading) => reading.battery,
            // The device answered with an error: Solaar reads no battery.
            Err(Error::Refused(_)) => None,
            Err(e) => panic!("{case}: {e:?}"),
        };
        assert_eq!(battery_json(&battery), vector["battery"], "{case}");
        if hidpp10 {
            assert_eq!(serde_json::json!(registers), vector["kept"], "{case}");
        }
        script.assert_done();
    }
    sources.sort();
    sources.dedup();
    assert_eq!(
        sources,
        ["1000", "1001", "1004", "1f20", "register 07", "register 0d"],
        "every source read has a vector"
    );
}

#[test]
fn battery_events_read_as_solaar_reads_them() {
    let vectors = group("battery_events");
    for vector in vectors {
        let mut script = Script::new(&vector);
        let case = script.case.clone();
        script.table = table_of(&vector);
        let report = from_hex(vector["report"].as_str().unwrap()).unwrap();
        let n = receiver::notification(&report).unwrap_or_else(|| panic!("{case}: a notification"));
        let event = if vector["protocol"] == "1.0" {
            battery::register_notification(n.sub_id, n.address, n.data)
        } else {
            let feature = script
                .table
                .iter()
                .find(|f| f.index == n.sub_id)
                .map(|f| f.id)
                .unwrap_or_else(|| panic!("{case}: a feature at {}", n.sub_id));
            battery::notification(&mut script, feature, n.address, n.data)
                .unwrap_or_else(|e| panic!("{case}: {e:?}"))
        };
        let previous = battery_from(&vector["previous"]);
        match event {
            Some(Event::Battery(battery)) => {
                let battery = battery.map(|b| battery::keep_level(Some(&previous), b));
                assert_eq!(battery_json(&battery), vector["battery"], "{case}");
                assert_eq!(vector["inactive"], false, "{case}");
            }
            Some(Event::Inactive) => {
                assert_eq!(vector["inactive"], true, "{case}");
                assert!(vector.get("battery").is_none(), "{case}");
            }
            None => {
                assert_eq!(vector["inactive"], false, "{case}");
                assert!(
                    vector.get("battery").is_none(),
                    "{case}: {}",
                    vector["battery"]
                );
            }
        }
        script.assert_done();
    }
}

#[test]
fn setting_events_read_as_solaar_reads_them() {
    let vectors = group("setting_events");
    for vector in vectors {
        let mut script = Script::new(&vector);
        let case = script.case.clone();
        script.table = table_of(&vector);
        let report = from_hex(vector["report"].as_str().unwrap()).unwrap();
        let n = receiver::notification(&report).unwrap_or_else(|| panic!("{case}: a notification"));
        let feature = script
            .table
            .iter()
            .find(|f| f.index == n.sub_id)
            .map(|f| f.id)
            .unwrap_or_else(|| panic!("{case}: a feature at {}", n.sub_id));
        let changed = notify::setting_change(&mut script, feature, n.address, n.data)
            .unwrap_or_else(|e| panic!("{case}: {e:?}"));
        let changed = match changed {
            Some((setting, value)) => Value::Array(vec![setting.into(), value]),
            None => Value::Null,
        };
        assert_eq!(changed, vector["changed"], "{case}");
        script.assert_done();
    }
}

/// The spec's "Kinds" table, by Solaar's setting names.
fn spec_kinds(name: &str) -> &'static [Kind] {
    use Kind::*;
    match name {
        "hand-detection"
        | "smooth-scroll"
        | "side-scroll"
        | "fn-swap"
        | "hi-res-scroll"
        | "hires-smooth-invert"
        | "hires-smooth-resolution"
        | "thumb-scroll-invert"
        | "led_control"
        | "crown-smooth"
        | "mr-key-led" => &[Toggle],
        "dpi-old"
        | "dpi"
        | "scroll-ratchet"
        | "onboard_profiles"
        | "report_rate"
        | "report_rate_extended"
        | "backlight"
        | "multiplatform"
        | "change-host"
        | "haptic-play" => &[Choice],
        "haptic-level" => &[Choice, Range],
        "scroll-ratchet-torque"
        | "smart-shift"
        | "pointer_speed"
        | "backlight_level"
        | "backlight_duration_hands_out"
        | "backlight_duration_hands_in"
        | "backlight_duration_powered"
        | "backlight-timed"
        | "brightness_control"
        | "sidetone"
        | "adc_power_management"
        | "analog-button-tuning"
        | "force-sensing" => &[Range],
        "dpi_extended"
        | "reprogrammable-keys"
        | "persistent-remappable-keys"
        | "disable-keyboard-keys"
        | "m-key-leds"
        | "gesture2-gestures" => &[ChoiceMap],
        "equalizer" | "gesture2-params" => &[MultiRange],
        "led_zone_" => &[Effect],
        _ => &[],
    }
}

#[test]
fn every_solaar_setting_class_is_ported_or_excluded() {
    let classes = golden()["classes"].as_array().unwrap().clone();
    assert_eq!(classes.len(), 92, "Solaar 1.1.20 has 92 setting classes");
    let names: Vec<&str> = CLASSES.iter().map(|c| c.class).collect();
    let solaar: Vec<&str> = classes.iter().map(|c| c[0].as_str().unwrap()).collect();
    assert_eq!(names, solaar, "the list is Solaar's, in its order");
    let (mut ported, mut excluded) = (0, 0);
    for (entry, class) in CLASSES.iter().zip(&classes) {
        assert_eq!(entry.name, class[1], "{}", entry.class);
        match (class[2].as_str().unwrap(), entry.status) {
            ("ported", Status::Ported(kinds)) => {
                assert_eq!(kinds, spec_kinds(entry.name), "{}'s kinds", entry.class);
                ported += 1;
            }
            ("excluded", Status::Excluded(reason)) => {
                assert!(!reason.is_empty(), "{} needs a reason", entry.class);
                excluded += 1;
            }
            (status, _) => panic!("{} is {status} in the spec", entry.class),
        }
    }
    assert_eq!((ported, excluded), (50, 42));
}

/// A built setting's spec as the golden file has it.
fn spec_json(setting: &Setting) -> Value {
    let spec = setting.spec();
    let mut json = serde_json::json!({
        "class": setting.class(),
        "id": spec.id,
        "label": spec.label,
        "description": spec.description,
        "kind": spec.kind,
    });
    match spec.kind {
        Kind::Choice => {
            json["choices"] = serde_json::to_value(&spec.choices).unwrap();
        }
        Kind::Range => {
            json["minimum"] = spec.minimum.into();
            json["maximum"] = spec.maximum.into();
        }
        Kind::ChoiceMap => {
            json["keys"] = serde_json::to_value(&spec.keys).unwrap();
            // A map of toggles has its choices once, for every key.
            if spec.key_choices.is_empty() {
                json["choices"] = serde_json::to_value(&spec.choices).unwrap();
            } else {
                json["key_choices"] = serde_json::to_value(&spec.key_choices).unwrap();
            }
        }
        Kind::MultiRange => {
            json["keys"] = serde_json::to_value(&spec.keys).unwrap();
            json["minimum"] = spec.minimum.into();
            json["maximum"] = spec.maximum.into();
        }
        Kind::Effect => {
            json["effects"] = serde_json::to_value(&spec.effects).unwrap();
        }
        _ => {}
    }
    json
}

fn find<'a>(built: &'a mut [Setting], case: &str, id: &Value) -> &'a mut Setting {
    built
        .iter_mut()
        .find(|s| s.spec().id == id.as_str().unwrap())
        .unwrap_or_else(|| panic!("{case}: no setting {id}"))
}

/// Builds each vector's settings as Solaar does, then reads and writes
/// them; returns the classes built.
fn settings_group(name: &str) -> Vec<String> {
    let mut classes = Vec::new();
    for vector in group(name) {
        let case = vector["case"].as_str().unwrap().to_string();
        let table = table_of(&vector);
        let hidpp10 = vector["protocol"] == "1.0";
        let registers: Vec<&str> = vector["registers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r.as_str().unwrap())
            .collect();
        let mut script = Script::of(&case, &vector["build"], &table);
        let built = settings::build(&mut script, hidpp10, &registers, &host_name());
        script.assert_done();
        if vector["stopped"] == true {
            assert!(
                matches!(built, Err(Error::Refused(_))),
                "{case}: Solaar stopped"
            );
            continue;
        }
        let mut built = built.unwrap_or_else(|e| panic!("{case}: {e:?}"));
        let specs: Vec<Value> = built.iter().map(spec_json).collect();
        assert_eq!(
            Value::Array(specs),
            with_tables(&vector["settings"]),
            "{case}"
        );
        classes.extend(built.iter().map(|s| s.class().to_string()));
        for read in vector["reads"].as_array().unwrap() {
            let mut script = Script::of(&case, &read["exchanges"], &table);
            let setting = find(&mut built, &case, &read["setting"]);
            if !setting.spec().readable {
                // Solaar makes its value up, without asking.
                script.assert_done();
                continue;
            }
            let got = setting.read(&mut script);
            let id = &read["setting"];
            match got {
                Ok(value) => assert_eq!(value, read["value"], "{case}: {id}"),
                // A register refused: Solaar reads nothing.
                Err(Error::Refused(_)) if hidpp10 => {
                    assert_eq!(read["value"], Value::Null, "{case}: {id}")
                }
                Err(Error::Invalid(_)) => assert_eq!(read["error"], true, "{case}: {id}"),
                Err(e) => panic!("{case}: {id}: {e:?}"),
            }
            script.assert_done();
        }
        for write in vector["writes"].as_array().unwrap() {
            let mut script = Script::of(&case, &write["exchanges"], &table);
            let setting = find(&mut built, &case, &write["setting"]);
            let got = setting.write(&mut script, &write["value"]);
            let id = &write["setting"];
            assert_eq!(
                got.is_err(),
                write["error"] == true,
                "{case}: {id} = {}: {got:?}",
                write["value"]
            );
            script.assert_done();
        }
    }
    classes
}

#[test]
fn simple_settings_build_read_and_write_as_solaar_does() {
    let mut classes = settings_group("simple");
    classes.sort();
    classes.dedup();
    assert_eq!(
        classes,
        [
            "CrownSmooth",
            "DualPlatform",
            "FnSwap",
            "HiResScroll",
            "HiresSmoothInvert",
            "HiresSmoothResolution",
            "K375sFnSwap",
            "MRKeyLED",
            "NewFnSwap",
            "PointerSpeed",
            "RegisterDpi",
            "RegisterFnSwap",
            "RegisterHandDetection",
            "RegisterSideScroll",
            "RegisterSmoothScroll",
            "ScrollRatchet",
            "ScrollRatchetEnhanced",
            "ScrollRatchetTorque",
            "SmartShift",
            "SmartShiftEnhanced",
            "ThumbInvert",
        ],
        "every simple class has a vector"
    );
}

#[test]
fn dpi_report_rate_and_onboard_profiles_as_solaar_does_them() {
    let mut classes = settings_group("performance");
    classes.sort();
    classes.dedup();
    assert_eq!(
        classes,
        [
            "AdjustableDpi",
            "ExtendedAdjustableDpi",
            "ExtendedReportRate",
            "OnboardProfiles",
            "ReportRate",
        ],
        "every performance class has a vector"
    );
}

#[test]
fn sidetone_equalizer_and_power_management_as_solaar_does_them() {
    let mut classes = settings_group("audio");
    classes.sort();
    classes.dedup();
    assert_eq!(
        classes,
        ["ADCPower", "Equalizer", "Sidetone"],
        "every audio class has a vector"
    );
}

#[test]
fn host_keys_haptics_force_and_analog_buttons_as_solaar_does_them() {
    let mut classes = settings_group("input");
    classes.sort();
    classes.dedup();
    assert_eq!(
        classes,
        [
            "AnalogButtonTuning",
            "ChangeHost",
            "DisableKeyboardKeys",
            "ForceSensing",
            "HapticLevel",
            "MKeyLEDs",
            "Multiplatform",
            "PlayHapticWaveForm",
        ],
        "every input class has a vector"
    );
}

#[test]
fn reprogrammable_and_persistent_keys_as_solaar_does_them() {
    let mut classes = settings_group("keys");
    classes.sort();
    classes.dedup();
    assert_eq!(
        classes,
        ["PersistentRemappableAction", "ReprogrammableKeys"],
        "every key class has a vector"
    );
}

#[test]
fn gestures_and_their_parameters_as_solaar_does_them() {
    let mut classes = settings_group("gestures");
    classes.sort();
    classes.dedup();
    assert_eq!(
        classes,
        ["Gesture2Gestures", "Gesture2Params"],
        "every gesture class has a vector"
    );
}

#[test]
fn backlights_and_brightness_as_solaar_does_them() {
    let mut classes = settings_group("lighting");
    classes.sort();
    classes.dedup();
    assert_eq!(
        classes,
        [
            "Backlight2",
            "Backlight2DurationHandsIn",
            "Backlight2DurationHandsOut",
            "Backlight2DurationPowered",
            "Backlight2Level",
            "Backlight3",
            "BrightnessControl",
        ],
        "every backlight and brightness class has a vector"
    );
}

#[test]
fn led_control_and_zone_effects_as_solaar_does_them() {
    let mut classes = settings_group("zones");
    classes.sort();
    classes.dedup();
    assert_eq!(
        classes,
        ["LEDControl", "LEDZoneSetting"],
        "every LED zone class has a vector"
    );
}

/// The groups whose vectors build settings.
const SETTING_GROUPS: &[&str] = &[
    "simple",
    "performance",
    "audio",
    "input",
    "keys",
    "gestures",
    "lighting",
    "zones",
];

#[test]
fn every_ported_class_battery_source_and_receiver_family_has_a_vector() {
    // Setting classes: what the vectors' settings were built as.
    let mut classes: Vec<String> = SETTING_GROUPS
        .iter()
        .flat_map(|name| group(name))
        .flat_map(|vector| vector["settings"].as_array().cloned().unwrap_or_default())
        .map(|setting| setting["class"].as_str().unwrap().to_string())
        .collect();
    classes.sort();
    classes.dedup();
    let mut ported: Vec<String> = CLASSES
        .iter()
        .filter(|c| matches!(c.status, Status::Ported(_)))
        .map(|c| c.class.to_string())
        .collect();
    ported.sort();
    assert_eq!(classes, ported, "every ported class, and only those");

    // Battery sources: a read each answered, and solar's events.
    let mut sources = Vec::new();
    for vector in group("battery") {
        for exchange in vector["exchanges"].as_array().unwrap() {
            if exchange.get("reply").is_none() {
                continue;
            }
            match (exchange["feature"].as_str(), exchange["sub_id"].as_str()) {
                (Some(feature), _) => sources.push(feature.to_string()),
                (None, Some("81")) => sources.push(format!(
                    "register {}",
                    exchange["address"].as_str().unwrap()
                )),
                _ => {}
            }
        }
    }
    for vector in group("battery_events") {
        let report = from_hex(vector["report"].as_str().unwrap()).unwrap();
        let n = receiver::notification(&report).unwrap();
        if let Some(feature) = table_of(&vector).iter().find(|f| f.index == n.sub_id)
            && vector.get("battery").is_some()
        {
            sources.push(format!("{:04x} event", feature.id));
        }
    }
    for source in [
        "1000",
        "1001",
        "1004",
        "1f20",
        "4301 event",
        "register 07",
        "register 0d",
    ] {
        assert!(
            sources.iter().any(|s| s == source),
            "no vector reads {source}"
        );
    }

    // Receiver families: each one in the tables.
    let families: Vec<ReceiverFamily> = group("receivers")
        .iter()
        .map(|vector| family(vector["family"].as_str().unwrap()))
        .collect();
    for receiver in famulus_devicedb::logitech::tables().receivers {
        assert!(
            families.contains(&receiver.family),
            "no vector for {:?}'s family",
            receiver.name
        );
    }
}
