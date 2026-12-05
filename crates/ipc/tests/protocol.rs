// SPDX-License-Identifier: GPL-3.0-or-later
//! Protocol 1 messages: JSON-RPC 2.0, one object per line.

use famulus_ipc::{
    Call, ClaimStatus, DeviceParams, Event, HelloParams, HelloResult, InterfaceStatus, LineReader,
    Message, PROTOCOL, RpcError, SettingParams, WriteParams, codes, negotiate, parse_line,
};
use famulus_model::{
    Battery, BatteryState, DeviceInfo, DeviceKind, DeviceStatus, HidInterface, SupportLevel,
};
use serde_json::{Value, json};
use std::io::{self, Read};

fn iface() -> HidInterface {
    HidInterface {
        id: "046d:c54d:2".into(),
        vendor_id: 0x046d,
        product_id: 0xc54d,
        interface_number: 2,
        usage_page: 0xff00,
        usage: 1,
        manufacturer: "Logitech".into(),
        product: "USB Receiver".into(),
    }
}

fn mouse() -> DeviceStatus {
    DeviceStatus {
        info: DeviceInfo {
            id: "logitech:0CBB4C34".into(),
            name: "PRO X SUPERLIGHT".into(),
            kind: DeviceKind::Mouse,
            driver: "logitech".into(),
            support: SupportLevel::Verified,
            via: Some("logitech:receiver-1".into()),
        },
        online: false,
        battery: None,
    }
}

#[test]
fn parses_a_request_without_params() {
    let msg = parse_line(r#"{"jsonrpc":"2.0","id":7,"method":"devices.list"}"#).unwrap();
    assert_eq!(
        msg,
        Message::Request {
            id: json!(7),
            method: "devices.list".into(),
            params: Value::Null
        }
    );
}

#[test]
fn malformed_json_is_a_parse_error() {
    assert_eq!(
        parse_line("{not json").unwrap_err().code,
        codes::PARSE_ERROR
    );
}

#[test]
fn json_that_is_not_a_message_is_an_invalid_request() {
    for line in [
        r#"[1,2]"#,
        r#"{"jsonrpc":"2.0","id":1}"#,
        r#"{"jsonrpc":"1.0","method":"x"}"#,
    ] {
        assert_eq!(
            parse_line(line).unwrap_err().code,
            codes::INVALID_REQUEST,
            "{line}"
        );
    }
}

#[test]
fn messages_survive_a_round_trip_through_a_line() {
    let messages = [
        Message::Request {
            id: json!(1),
            method: "hello".into(),
            params: json!({"a": 1}),
        },
        Message::Notification {
            method: "device.removed".into(),
            params: json!({"device": "x"}),
        },
        Message::Response {
            id: json!(1),
            result: Ok(json!([1, 2])),
        },
        Message::Response {
            id: json!(2),
            result: Err(RpcError::new(codes::METHOD_NOT_FOUND, "nope")),
        },
        Message::Response {
            id: json!(3),
            result: Err(RpcError::new(codes::LOCKED, "locked")
                .with_data(json!({"locked_by": "onboard_profiles", "value": 1}))),
        },
    ];
    for msg in messages {
        let line = msg.to_line();
        assert!(
            line.ends_with('\n') && !line[..line.len() - 1].contains('\n'),
            "{line:?}"
        );
        assert_eq!(parse_line(line.trim_end()).unwrap(), msg);
    }
}

#[test]
fn unknown_methods_are_method_not_found() {
    assert_eq!(
        Call::parse("devices.frobnicate", Value::Null)
            .unwrap_err()
            .code,
        codes::METHOD_NOT_FOUND
    );
}

#[test]
fn bad_params_are_invalid_params() {
    let err = Call::parse("hello", json!({"client": 1, "protocol": "zero"})).unwrap_err();
    assert_eq!(err.code, codes::INVALID_PARAMS);
}

/// Every protocol 1 request, with its params as they go over the wire.
fn every_call() -> Vec<(Call, &'static str, Value)> {
    let device = || "demo:mouse".to_string();
    vec![
        (
            Call::Hello(HelloParams {
                client: "famulusctl".into(),
                protocol: PROTOCOL,
            }),
            "hello",
            json!({"client": "famulusctl", "protocol": PROTOCOL}),
        ),
        (Call::DevicesList, "devices.list", Value::Null),
        (
            Call::DeviceSnapshot(DeviceParams { device: device() }),
            "device.snapshot",
            json!({"device": "demo:mouse"}),
        ),
        (
            Call::SettingRead(SettingParams {
                device: device(),
                setting: "report_rate".into(),
            }),
            "setting.read",
            json!({"device": "demo:mouse", "setting": "report_rate"}),
        ),
        (
            Call::SettingWrite(WriteParams {
                device: device(),
                setting: "dpi_extended".into(),
                value: json!([["X", 800], ["Y", 800]]),
            }),
            "setting.write",
            json!({"device": "demo:mouse", "setting": "dpi_extended",
                   "value": [["X", 800], ["Y", 800]]}),
        ),
        (
            Call::DeviceProbe(DeviceParams { device: device() }),
            "device.probe",
            json!({"device": "demo:mouse"}),
        ),
        (Call::InterfacesList, "interfaces.list", Value::Null),
        (Call::EventsSubscribe, "events.subscribe", Value::Null),
    ]
}

#[test]
fn every_request_parses_from_its_method_and_params() {
    for (call, method, params) in every_call() {
        assert_eq!(Call::parse(method, params).unwrap(), call, "{method}");
    }
    // Methods without params accept an empty object too.
    assert_eq!(
        Call::parse("events.subscribe", json!({})).unwrap(),
        Call::EventsSubscribe
    );
}

#[test]
fn every_request_round_trips_through_to_request() {
    for (call, method, params) in every_call() {
        let (sent_method, sent_params) = call.to_request();
        assert_eq!((sent_method, &sent_params), (method, &params), "{method}");
        assert_eq!(Call::parse(sent_method, sent_params).unwrap(), call);
    }
}

#[test]
fn an_action_write_may_leave_the_value_out() {
    assert_eq!(
        Call::parse(
            "setting.write",
            json!({"device": "demo:rival", "setting": "rainbow"})
        )
        .unwrap(),
        Call::SettingWrite(WriteParams {
            device: "demo:rival".into(),
            setting: "rainbow".into(),
            value: Value::Null,
        })
    );
}

#[test]
fn requests_missing_their_params_are_invalid_params() {
    for method in [
        "device.snapshot",
        "setting.read",
        "setting.write",
        "device.probe",
    ] {
        let err = Call::parse(method, Value::Null).unwrap_err();
        assert_eq!(err.code, codes::INVALID_PARAMS, "{method}");
        assert!(err.message.contains(method), "{method}: {}", err.message);
    }
    let err = Call::parse("setting.read", json!({"device": "demo:mouse"})).unwrap_err();
    assert_eq!(err.code, codes::INVALID_PARAMS);
}

#[test]
fn a_protocol_0_client_gets_protocol_mismatch() {
    assert_eq!(PROTOCOL, 1);
    let err = negotiate(&HelloParams {
        client: "m0".into(),
        protocol: 0,
    })
    .unwrap_err();
    assert_eq!(err.code, codes::PROTOCOL_MISMATCH);
    assert_eq!(err.code, -32001);
    assert!(err.message.contains("protocol 0"), "{}", err.message);
}

#[test]
fn every_error_code_has_its_number() {
    let all = [
        (codes::UNKNOWN_DEVICE, -32010),
        (codes::UNKNOWN_SETTING, -32011),
        (codes::INVALID_VALUE, -32012),
        (codes::LOCKED, -32013),
        (codes::OFFLINE, -32014),
        (codes::DEVICE_ERROR, -32015),
        (codes::TIMEOUT, -32016),
    ];
    for (code, number) in all {
        assert_eq!(code, number);
        let err = RpcError::new(code, "x");
        let response = Message::Response {
            id: json!(1),
            result: Err(err.clone()),
        };
        assert_eq!(parse_line(response.to_line().trim_end()).unwrap(), response);
    }
}

#[test]
fn error_data_is_carried_and_left_out_when_absent() {
    let plain = serde_json::to_value(RpcError::new(codes::OFFLINE, "offline")).unwrap();
    assert_eq!(plain, json!({"code": -32014, "message": "offline"}));
    let invalid = RpcError::new(codes::INVALID_VALUE, "invalid value")
        .with_data(json!("33 isn't on a step of 5 from 0"));
    let value = serde_json::to_value(&invalid).unwrap();
    assert_eq!(value["data"], json!("33 isn't on a step of 5 from 0"));
    assert_eq!(serde_json::from_value::<RpcError>(value).unwrap(), invalid);
}

#[test]
fn hello_negotiates_the_protocol_version() {
    assert!(
        negotiate(&HelloParams {
            client: "t".into(),
            protocol: PROTOCOL
        })
        .is_ok()
    );
    let err = negotiate(&HelloParams {
        client: "t".into(),
        protocol: PROTOCOL + 1,
    })
    .unwrap_err();
    assert_eq!(err.code, codes::PROTOCOL_MISMATCH);
    let result = HelloResult {
        daemon: "famulusd".into(),
        version: "1".into(),
        protocol: PROTOCOL,
    };
    assert_eq!(
        serde_json::to_value(&result).unwrap()["protocol"],
        json!(PROTOCOL)
    );
}

/// Every protocol 1 event, with its method and params.
fn every_event() -> Vec<(Event, &'static str, Value)> {
    let battery = Battery {
        level: Some(73),
        state: BatteryState::Discharging,
        voltage_mv: None,
    };
    vec![
        (
            Event::DeviceAdded(mouse()),
            "device.added",
            serde_json::to_value(mouse()).unwrap(),
        ),
        (
            Event::DeviceRemoved {
                device: "demo:mouse".into(),
            },
            "device.removed",
            json!({"device": "demo:mouse"}),
        ),
        (
            Event::DeviceOnline {
                device: "demo:mouse".into(),
                online: true,
            },
            "device.online",
            json!({"device": "demo:mouse", "online": true}),
        ),
        (
            Event::BatteryChanged {
                device: "demo:mouse".into(),
                battery: Some(battery),
            },
            "battery.changed",
            json!({"device": "demo:mouse",
                   "battery": {"level": 73, "state": "discharging", "voltage_mv": null}}),
        ),
        (
            Event::BatteryChanged {
                device: "demo:mouse".into(),
                battery: None,
            },
            "battery.changed",
            json!({"device": "demo:mouse", "battery": null}),
        ),
        (
            Event::SettingChanged {
                device: "demo:mouse".into(),
                setting: "report_rate".into(),
                value: json!(500),
            },
            "setting.changed",
            json!({"device": "demo:mouse", "setting": "report_rate", "value": 500}),
        ),
    ]
}

#[test]
fn every_event_has_its_method_and_params_and_round_trips() {
    for (event, method, params) in every_event() {
        let message = event.to_message();
        assert_eq!(
            message,
            Message::Notification {
                method: method.into(),
                params: params.clone()
            },
            "{method}"
        );
        let parsed = parse_line(message.to_line().trim_end()).unwrap();
        assert_eq!(Event::from_message(&parsed), Some(event), "{method}");
    }
}

#[test]
fn device_added_carries_the_same_item_as_devices_list() {
    let Message::Notification { params, .. } = Event::DeviceAdded(mouse()).to_message() else {
        panic!("expected a notification");
    };
    assert_eq!(params["id"], json!("logitech:0CBB4C34"));
    assert_eq!(params["via"], json!("logitech:receiver-1"));
    assert_eq!(params["online"], json!(false));
}

#[test]
fn unknown_and_malformed_notifications_are_not_events() {
    for message in [
        Message::Notification {
            method: "device.exploded".into(),
            params: json!({"device": "x"}),
        },
        Message::Notification {
            method: "device.online".into(),
            params: json!({"device": "x"}),
        },
        Message::Response {
            id: json!(1),
            result: Ok(Value::Null),
        },
    ] {
        assert_eq!(Event::from_message(&message), None, "{message:?}");
    }
}

#[test]
fn events_name_their_device() {
    for (event, _, _) in every_event() {
        let expected = if matches!(event, Event::DeviceAdded(_)) {
            "logitech:0CBB4C34"
        } else {
            "demo:mouse"
        };
        assert_eq!(event.device(), expected);
    }
}

#[test]
fn interfaces_list_items_add_their_claim_to_the_interface() {
    let items = [
        InterfaceStatus {
            interface: iface(),
            status: ClaimStatus::Unclaimed,
            driver: None,
            error: None,
        },
        InterfaceStatus {
            interface: iface(),
            status: ClaimStatus::Failed,
            driver: Some("logitech".into()),
            error: Some("permission denied".into()),
        },
    ];
    let value = serde_json::to_value(&items).unwrap();
    assert_eq!(value[0]["id"], json!("046d:c54d:2"));
    assert_eq!(value[0]["usage_page"], json!(0xff00));
    assert_eq!(value[0]["status"], json!("unclaimed"));
    assert_eq!(value[1]["status"], json!("failed"));
    assert_eq!(value[1]["driver"], json!("logitech"));
    assert_eq!(value[1]["error"], json!("permission denied"));
    assert_eq!(
        serde_json::from_value::<Vec<InterfaceStatus>>(value).unwrap(),
        items
    );
    assert_eq!(
        serde_json::to_value(ClaimStatus::Claimed).unwrap(),
        json!("claimed")
    );
}

/// Hands out its data in fixed-size pieces, like a socket might.
struct Chunked {
    data: Vec<u8>,
    pos: usize,
    chunk: usize,
}

impl Read for Chunked {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.chunk.min(buf.len()).min(self.data.len() - self.pos);
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

#[test]
fn line_reader_joins_split_lines_and_splits_joined_ones() {
    for chunk in [1, 3, 64] {
        let data = b"{\"a\":1}\n{\"b\":2}\n\n{\"c\":3}".to_vec();
        let mut lines = LineReader::new(Chunked {
            data,
            pos: 0,
            chunk,
        });
        let mut got = Vec::new();
        while let Some(line) = lines.next_line().unwrap() {
            got.push(line);
        }
        assert_eq!(
            got,
            ["{\"a\":1}", "{\"b\":2}", "{\"c\":3}"],
            "chunk size {chunk}"
        );
    }
}

#[test]
fn line_reader_rejects_oversized_lines() {
    let data = vec![b'x'; LineReader::<Chunked>::MAX_LINE + 1];
    let mut lines = LineReader::new(Chunked {
        data,
        pos: 0,
        chunk: 4096,
    });
    assert_eq!(
        lines.next_line().unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}
