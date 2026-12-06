// SPDX-License-Identifier: GPL-3.0-or-later
//! Golden vectors (m1-logitech criterion 5): what Solaar 1.1.20 sends and
//! makes of the answers, recorded by tools/golden/solaar.py. The driver must
//! send the same requests, in the same order, and make the same of them.
//! One test per group.

use famulus_devicedb::logitech::ReceiverFamily;
use famulus_drivers::logitech::channel::{Channel, FeatureTable};
use famulus_drivers::logitech::discovery::{self, FirmwareKind};
use famulus_drivers::logitech::hidpp::{self, Error};
use famulus_drivers::logitech::receiver::{self, Link};
use famulus_hid::from_hex;
use serde_json::Value;
use std::collections::VecDeque;

const GOLDEN: &str = include_str!("golden/solaar-1.1.20.json");

fn golden() -> Value {
    serde_json::from_str(GOLDEN).expect("the golden file is JSON")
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
        let answer = match (&value["reply"], &value["error"]) {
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
        next.answer
    }
}

impl Channel for Script {
    fn feature(&mut self, feature: u16, function: u8, params: &[u8]) -> Result<Vec<u8>, Error> {
        self.answer(Target::Feature(feature, function), params)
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
