// SPDX-License-Identifier: GPL-3.0-or-later
//! Golden vectors: what rivalcfg 4.17.0 sends for sample values of every
//! setting of every connection, recorded by tools/golden/rivalcfg.py. The
//! engine's codecs must send the same report type and bytes.

use famulus_devicedb::{Connection, ConnectionDef, Family, families};
use famulus_drivers::steelseries::codec;
use famulus_hid::ReportType;
use serde_json::Value;
use std::collections::BTreeSet;

const GOLDEN: &str = include_str!("golden/rivalcfg-4.17.0.json");

struct Vector {
    file: String,
    connection: Connection,
    /// A setting and its value, or a request (save, battery, firmware).
    setting: Option<String>,
    value: Value,
    request: Option<String>,
    report: ReportType,
    bytes: Vec<u8>,
}

impl Vector {
    fn place(&self) -> String {
        format!(
            "{} over {}: {}",
            self.file,
            self.connection.label(),
            self.setting
                .as_deref()
                .map(|s| format!("{s} = {}", self.value))
                .or(self.request.clone())
                .unwrap_or_default()
        )
    }
}

fn golden() -> Value {
    serde_json::from_str(GOLDEN).expect("the golden file is JSON")
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect()
}

fn connection(name: &str) -> Connection {
    match name {
        "wired" => Connection::Wired,
        "2.4 GHz" => Connection::Wireless,
        other => panic!("unknown connection {other}"),
    }
}

fn vectors() -> Vec<Vector> {
    golden()["vectors"]
        .as_array()
        .expect("vectors")
        .iter()
        .map(|v| Vector {
            file: v["file"].as_str().unwrap().into(),
            connection: connection(v["connection"].as_str().unwrap()),
            setting: v["setting"].as_str().map(String::from),
            value: v["value"].clone(),
            request: v["request"].as_str().map(String::from),
            report: match v["report"].as_str().unwrap() {
                "output" => ReportType::Output,
                "feature" => ReportType::Feature,
                other => panic!("unknown report type {other}"),
            },
            bytes: hex(v["bytes"].as_str().unwrap()),
        })
        .collect()
}

fn family(file: &str) -> &'static Family {
    families()
        .iter()
        .find(|f| f.file == file)
        .unwrap_or_else(|| panic!("no definition {file}"))
}

fn connection_def(vector: &Vector) -> &'static ConnectionDef {
    family(&vector.file)
        .connection(vector.connection)
        .unwrap_or_else(|| panic!("{}: no such connection", vector.place()))
}

/// Fails listing every mismatch, so one run shows the whole damage.
fn assert_none(what: &str, mismatches: Vec<String>) {
    assert!(
        mismatches.is_empty(),
        "{} {what}:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

#[test]
fn the_vectors_are_rivalcfg_4_17_0s() {
    assert_eq!(golden()["rivalcfg"], "4.17.0");
    assert!(vectors().len() > 800);
}

#[test]
fn every_value_encodes_to_rivalcfgs_bytes() {
    let mut mismatches = Vec::new();
    for vector in vectors() {
        let Some(id) = &vector.setting else { continue };
        let def = family(&vector.file)
            .settings
            .iter()
            .find(|s| s.id == id)
            .unwrap_or_else(|| panic!("{}: no such setting", vector.place()));
        match codec::encode(def, vector.connection, &vector.value) {
            Ok((report, bytes)) if report == vector.report && bytes == vector.bytes => {}
            Ok((report, bytes)) => mismatches.push(format!(
                "{}\n  rivalcfg {:?} {}\n  famulus  {report:?} {}",
                vector.place(),
                vector.report,
                hex_text(&vector.bytes),
                hex_text(&bytes)
            )),
            Err(e) => mismatches.push(format!("{}: refused: {e:?}", vector.place())),
        }
    }
    assert_none("values encode differently from rivalcfg", mismatches);
}

#[test]
fn every_request_is_the_definitions_request() {
    let mut mismatches = Vec::new();
    for vector in vectors() {
        let Some(request) = &vector.request else {
            continue;
        };
        let def = connection_def(&vector);
        let request_def = match request.as_str() {
            "save" => def.save,
            "battery" => def.battery.expect("a battery read").request,
            "firmware" => def.firmware.expect("a firmware read"),
            other => panic!("unknown request {other}"),
        };
        let (report, bytes) = codec::request(&request_def);
        if report != vector.report || bytes != vector.bytes {
            mismatches.push(format!(
                "{}\n  rivalcfg {:?} {}\n  famulus  {report:?} {}",
                vector.place(),
                vector.report,
                hex_text(&vector.bytes),
                hex_text(&bytes)
            ));
        }
    }
    assert_none("requests differ from rivalcfg's", mismatches);
}

#[test]
fn every_setting_of_every_connection_has_a_vector() {
    let covered: BTreeSet<(String, &str, String)> = vectors()
        .into_iter()
        .filter_map(|v| Some((v.file, v.connection.label(), v.setting?)))
        .collect();
    let mut missing = Vec::new();
    for family in families() {
        for connection in family.connections {
            for setting in family.settings {
                let key = (
                    family.file.to_string(),
                    connection.connection.label(),
                    setting.id.to_string(),
                );
                if !covered.contains(&key) {
                    missing.push(format!(
                        "{} over {}: {}",
                        family.file,
                        connection.connection.label(),
                        setting.id
                    ));
                }
            }
        }
    }
    assert_none("settings have no vector", missing);
}

#[test]
fn every_connection_has_its_save_battery_and_firmware_vectors() {
    let covered: BTreeSet<(String, &str, String)> = vectors()
        .into_iter()
        .filter_map(|v| Some((v.file, v.connection.label(), v.request?)))
        .collect();
    let mut missing = Vec::new();
    for family in families() {
        for connection in family.connections {
            let mut needed = vec!["save"];
            if connection.battery.is_some() {
                needed.push("battery");
            }
            if connection.firmware.is_some() {
                needed.push("firmware");
            }
            for request in needed {
                let key = (
                    family.file.to_string(),
                    connection.connection.label(),
                    request.to_string(),
                );
                if !covered.contains(&key) {
                    missing.push(format!(
                        "{} over {}: {request}",
                        family.file,
                        connection.connection.label()
                    ));
                }
            }
        }
    }
    assert_none("requests have no vector", missing);
}

#[test]
fn no_vector_names_a_setting_the_definitions_lack() {
    for vector in vectors() {
        connection_def(&vector);
        if let Some(id) = &vector.setting {
            assert!(
                family(&vector.file).settings.iter().any(|s| s.id == id),
                "{}",
                vector.place()
            );
        }
    }
}

fn hex_text(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
