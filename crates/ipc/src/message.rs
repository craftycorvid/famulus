// SPDX-License-Identifier: GPL-3.0-or-later
//! JSON-RPC 2.0 messages and their one-line encoding.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::fmt;

/// JSON-RPC error codes used by Famulus.
pub mod codes {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    /// The client speaks a protocol version the daemon doesn't.
    pub const PROTOCOL_MISMATCH: i64 = -32001;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (code {})", self.message, self.code)
    }
}

impl std::error::Error for RpcError {}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Response {
        id: Value,
        result: Result<Value, RpcError>,
    },
}

impl Message {
    pub fn method(&self) -> Option<&str> {
        match self {
            Message::Request { method, .. } | Message::Notification { method, .. } => Some(method),
            Message::Response { .. } => None,
        }
    }

    pub fn to_value(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("jsonrpc".into(), json!("2.0"));
        match self {
            Message::Request { id, method, params } => {
                obj.insert("id".into(), id.clone());
                obj.insert("method".into(), json!(method));
                if !params.is_null() {
                    obj.insert("params".into(), params.clone());
                }
            }
            Message::Notification { method, params } => {
                obj.insert("method".into(), json!(method));
                if !params.is_null() {
                    obj.insert("params".into(), params.clone());
                }
            }
            Message::Response { id, result } => {
                obj.insert("id".into(), id.clone());
                match result {
                    Ok(value) => obj.insert("result".into(), value.clone()),
                    Err(err) => obj.insert("error".into(), json!(err)),
                };
            }
        }
        Value::Object(obj)
    }

    /// The message as one line of JSON, newline included. JSON escapes any
    /// newline inside strings, so the line never contains another one.
    pub fn to_line(&self) -> String {
        let mut line = self.to_value().to_string();
        line.push('\n');
        line
    }
}

fn invalid(why: &str) -> RpcError {
    RpcError::new(codes::INVALID_REQUEST, format!("invalid message: {why}"))
}

/// Parses one line (without its newline) into a message.
pub fn parse_line(line: &str) -> Result<Message, RpcError> {
    let value: Value = serde_json::from_str(line)
        .map_err(|e| RpcError::new(codes::PARSE_ERROR, format!("parse error: {e}")))?;
    let Value::Object(mut obj) = value else {
        return Err(invalid("not a JSON object"));
    };
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(invalid(r#""jsonrpc" must be "2.0""#));
    }
    let id = obj.remove("id");
    if let Some(method) = obj.remove("method") {
        let Value::String(method) = method else {
            return Err(invalid(r#""method" must be a string"#));
        };
        let params = obj.remove("params").unwrap_or(Value::Null);
        return Ok(match id {
            Some(id) => Message::Request { id, method, params },
            None => Message::Notification { method, params },
        });
    }
    let Some(id) = id else {
        return Err(invalid(r#"neither "method" nor "id""#));
    };
    match (obj.remove("result"), obj.remove("error")) {
        (Some(result), None) => Ok(Message::Response {
            id,
            result: Ok(result),
        }),
        (None, Some(error)) => {
            let error =
                serde_json::from_value(error).map_err(|_| invalid("malformed error object"))?;
            Ok(Message::Response {
                id,
                result: Err(error),
            })
        }
        _ => Err(invalid(
            r#"a response needs exactly one of "result" and "error""#,
        )),
    }
}
