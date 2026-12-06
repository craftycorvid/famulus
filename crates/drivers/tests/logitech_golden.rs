// SPDX-License-Identifier: GPL-3.0-or-later
//! Golden vectors (m1-logitech criterion 5): what Solaar 1.1.20 sends and
//! makes of the answers, recorded by tools/golden/solaar.py. The driver must
//! send the same requests, in the same order, and make the same of them.
//! One test per group.

use famulus_drivers::logitech::channel::{Channel, FeatureTable};
use famulus_drivers::logitech::discovery::{self, FirmwareKind};
use famulus_drivers::logitech::hidpp::{self, Error};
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

/// One recorded request and what answered it.
#[derive(Debug)]
struct Exchange {
    feature: u16,
    function: u8,
    params: Vec<u8>,
    answer: Result<Vec<u8>, Error>,
}

impl Exchange {
    fn parse(value: &Value) -> Exchange {
        let answer = match (&value["reply"], &value["error"]) {
            (Value::String(reply), _) => Ok(from_hex(reply).unwrap()),
            (_, Value::Number(code)) => Err(Error::Refused(hidpp::hidpp20_error(
                code.as_u64().unwrap() as u8,
            ))),
            _ => panic!("an exchange without a reply or an error: {value}"),
        };
        Exchange {
            feature: hex16(value["feature"].as_str().unwrap()),
            function: value["function"].as_u64().unwrap() as u8,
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

impl Channel for Script {
    fn feature(&mut self, feature: u16, function: u8, params: &[u8]) -> Result<Vec<u8>, Error> {
        let Some(next) = self.exchanges.pop_front() else {
            panic!(
                "{}: sent feature {feature:04x} function {function} ({}) after Solaar was done",
                self.case,
                famulus_hid::to_hex(params)
            )
        };
        assert_eq!(
            (
                next.feature,
                next.function,
                famulus_hid::to_hex(&next.params)
            ),
            (feature, function, famulus_hid::to_hex(params)),
            "{}: the request differs from Solaar's",
            self.case
        );
        next.answer
    }

    fn register(&mut self, sub_id: u8, address: u8, params: &[u8]) -> Result<Vec<u8>, Error> {
        panic!(
            "{}: register {sub_id:02x} {address:02x} ({}) isn't in the vector",
            self.case,
            famulus_hid::to_hex(params)
        )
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
