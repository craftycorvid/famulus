// SPDX-License-Identifier: GPL-3.0-or-later
//! Protocol v0: the methods and events on top of JSON-RPC.

use crate::message::{Message, RpcError, codes};
use famulus_model::HidInterface;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The protocol version this build speaks. `hello` must agree on it.
pub const PROTOCOL: u32 = 0;

pub mod methods {
    pub const HELLO: &str = "hello";
    pub const DEVICES_LIST: &str = "devices.list";
    pub const EVENTS_SUBSCRIBE: &str = "events.subscribe";
    pub const DEVICE_ADDED: &str = "device.added";
    pub const DEVICE_REMOVED: &str = "device.removed";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloParams {
    /// The client's name, for logs.
    pub client: String,
    pub protocol: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloResult {
    pub daemon: String,
    pub version: String,
    pub protocol: u32,
}

/// A request the daemon understands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    Hello(HelloParams),
    DevicesList,
    EventsSubscribe,
}

impl Call {
    pub fn parse(method: &str, params: Value) -> Result<Call, RpcError> {
        match method {
            methods::HELLO => serde_json::from_value(params)
                .map(Call::Hello)
                .map_err(|e| RpcError::new(codes::INVALID_PARAMS, format!("hello: {e}"))),
            methods::DEVICES_LIST => Ok(Call::DevicesList),
            methods::EVENTS_SUBSCRIBE => Ok(Call::EventsSubscribe),
            other => Err(RpcError::new(
                codes::METHOD_NOT_FOUND,
                format!("unknown method {other:?}"),
            )),
        }
    }
}

/// Checks that the client speaks our protocol version.
pub fn negotiate(hello: &HelloParams) -> Result<(), RpcError> {
    if hello.protocol == PROTOCOL {
        Ok(())
    } else {
        Err(RpcError::new(
            codes::PROTOCOL_MISMATCH,
            format!(
                "client speaks protocol {}, daemon speaks {PROTOCOL}",
                hello.protocol
            ),
        ))
    }
}

/// Something the daemon tells subscribers without being asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    DeviceAdded(HidInterface),
    DeviceRemoved { id: String },
}

#[derive(Deserialize)]
struct AddedParams {
    device: HidInterface,
}

#[derive(Deserialize)]
struct RemovedParams {
    id: String,
}

impl Event {
    pub fn to_message(&self) -> Message {
        let (method, params) = match self {
            Event::DeviceAdded(device) => (methods::DEVICE_ADDED, json!({ "device": device })),
            Event::DeviceRemoved { id } => (methods::DEVICE_REMOVED, json!({ "id": id })),
        };
        Message::Notification {
            method: method.into(),
            params,
        }
    }

    /// The event a notification carries; `None` for anything else, including
    /// notifications from a newer daemon that this client doesn't know.
    pub fn from_message(message: &Message) -> Option<Event> {
        let Message::Notification { method, params } = message else {
            return None;
        };
        match method.as_str() {
            methods::DEVICE_ADDED => serde_json::from_value::<AddedParams>(params.clone())
                .ok()
                .map(|p| Event::DeviceAdded(p.device)),
            methods::DEVICE_REMOVED => serde_json::from_value::<RemovedParams>(params.clone())
                .ok()
                .map(|p| Event::DeviceRemoved { id: p.id }),
            _ => None,
        }
    }
}
