// SPDX-License-Identifier: GPL-3.0-or-later
//! Protocol v0 messages: JSON-RPC 2.0, one object per line.

use famulus_ipc::{
    Call, Event, HelloParams, HelloResult, LineReader, Message, PROTOCOL, RpcError, codes,
    negotiate, parse_line,
};
use famulus_model::HidInterface;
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
            params: json!({"id": "x"}),
        },
        Message::Response {
            id: json!(1),
            result: Ok(json!([1, 2])),
        },
        Message::Response {
            id: json!(2),
            result: Err(RpcError {
                code: codes::METHOD_NOT_FOUND,
                message: "nope".into(),
            }),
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

#[test]
fn known_methods_parse() {
    assert_eq!(
        Call::parse(
            "hello",
            json!({"client": "famulusctl", "protocol": PROTOCOL})
        )
        .unwrap(),
        Call::Hello(HelloParams {
            client: "famulusctl".into(),
            protocol: PROTOCOL
        })
    );
    assert_eq!(
        Call::parse("devices.list", Value::Null).unwrap(),
        Call::DevicesList
    );
    assert_eq!(
        Call::parse("events.subscribe", json!({})).unwrap(),
        Call::EventsSubscribe
    );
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

#[test]
fn events_round_trip_as_notifications() {
    for event in [
        Event::DeviceAdded(iface()),
        Event::DeviceRemoved {
            id: "046d:c54d:2".into(),
        },
    ] {
        let msg = parse_line(event.to_message().to_line().trim_end()).unwrap();
        assert_eq!(Event::from_message(&msg), Some(event));
    }
    assert_eq!(
        Event::DeviceAdded(iface()).to_message().method(),
        Some("device.added")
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
