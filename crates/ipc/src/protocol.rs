// SPDX-License-Identifier: GPL-3.0-or-later
//! Protocol 1: the methods and events on top of JSON-RPC.

use crate::message::{Message, RpcError, codes};
use famulus_model::{Battery, DeviceStatus, HidInterface};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The protocol version this build speaks. `hello` must agree on it.
pub const PROTOCOL: u32 = 1;

pub mod methods {
    pub const HELLO: &str = "hello";
    pub const DEVICES_LIST: &str = "devices.list";
    pub const DEVICE_SNAPSHOT: &str = "device.snapshot";
    pub const SETTING_READ: &str = "setting.read";
    pub const SETTING_WRITE: &str = "setting.write";
    pub const DEVICE_PROBE: &str = "device.probe";
    pub const INTERFACES_LIST: &str = "interfaces.list";
    pub const EVENTS_SUBSCRIBE: &str = "events.subscribe";

    pub const DEVICE_ADDED: &str = "device.added";
    pub const DEVICE_REMOVED: &str = "device.removed";
    pub const DEVICE_ONLINE: &str = "device.online";
    pub const BATTERY_CHANGED: &str = "battery.changed";
    pub const SETTING_CHANGED: &str = "setting.changed";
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

/// `device.snapshot` and `device.probe`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceParams {
    pub device: String,
}

/// `setting.read`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingParams {
    pub device: String,
    pub setting: String,
}

/// `setting.write`. An action's value is null, and may be left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteParams {
    pub device: String,
    pub setting: String,
    #[serde(default)]
    pub value: Value,
}

/// Whether a driver took an interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimStatus {
    /// A driver claimed and opened it.
    Claimed,
    /// No driver wants it, so it isn't opened.
    Unclaimed,
    /// A driver claimed it, but it couldn't be opened; `error` says why.
    Failed,
}

/// One item of `interfaces.list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterfaceStatus {
    #[serde(flatten)]
    pub interface: HidInterface,
    pub status: ClaimStatus,
    /// The driver that claimed it.
    pub driver: Option<String>,
    /// Why it couldn't be opened, such as "permission denied".
    pub error: Option<String>,
}

/// A request the daemon understands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Call {
    Hello(HelloParams),
    DevicesList,
    DeviceSnapshot(DeviceParams),
    SettingRead(SettingParams),
    SettingWrite(WriteParams),
    DeviceProbe(DeviceParams),
    InterfacesList,
    EventsSubscribe,
}

impl Call {
    pub fn parse(method: &str, params: Value) -> Result<Call, RpcError> {
        Ok(match method {
            methods::HELLO => Call::Hello(typed(method, params)?),
            methods::DEVICES_LIST => Call::DevicesList,
            methods::DEVICE_SNAPSHOT => Call::DeviceSnapshot(typed(method, params)?),
            methods::SETTING_READ => Call::SettingRead(typed(method, params)?),
            methods::SETTING_WRITE => Call::SettingWrite(typed(method, params)?),
            methods::DEVICE_PROBE => Call::DeviceProbe(typed(method, params)?),
            methods::INTERFACES_LIST => Call::InterfacesList,
            methods::EVENTS_SUBSCRIBE => Call::EventsSubscribe,
            other => {
                return Err(RpcError::new(
                    codes::METHOD_NOT_FOUND,
                    format!("unknown method {other:?}"),
                ));
            }
        })
    }

    /// The method name and params, as a client sends them.
    pub fn to_request(&self) -> (&'static str, Value) {
        match self {
            Call::Hello(p) => (methods::HELLO, json!(p)),
            Call::DevicesList => (methods::DEVICES_LIST, Value::Null),
            Call::DeviceSnapshot(p) => (methods::DEVICE_SNAPSHOT, json!(p)),
            Call::SettingRead(p) => (methods::SETTING_READ, json!(p)),
            Call::SettingWrite(p) => (methods::SETTING_WRITE, json!(p)),
            Call::DeviceProbe(p) => (methods::DEVICE_PROBE, json!(p)),
            Call::InterfacesList => (methods::INTERFACES_LIST, Value::Null),
            Call::EventsSubscribe => (methods::EVENTS_SUBSCRIBE, Value::Null),
        }
    }
}

fn typed<T: DeserializeOwned>(method: &str, params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params)
        .map_err(|e| RpcError::new(codes::INVALID_PARAMS, format!("{method}: {e}")))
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
    /// Params: the device, as one item of `devices.list`.
    DeviceAdded(DeviceStatus),
    DeviceRemoved {
        device: String,
    },
    DeviceOnline {
        device: String,
        online: bool,
    },
    BatteryChanged {
        device: String,
        battery: Option<Battery>,
    },
    SettingChanged {
        device: String,
        setting: String,
        value: Value,
    },
}

impl Event {
    /// The device this event is about.
    pub fn device(&self) -> &str {
        match self {
            Event::DeviceAdded(status) => &status.info.id,
            Event::DeviceRemoved { device }
            | Event::DeviceOnline { device, .. }
            | Event::BatteryChanged { device, .. }
            | Event::SettingChanged { device, .. } => device,
        }
    }

    pub fn to_message(&self) -> Message {
        let (method, params) = match self {
            Event::DeviceAdded(status) => (methods::DEVICE_ADDED, json!(status)),
            Event::DeviceRemoved { device } => (methods::DEVICE_REMOVED, json!({"device": device})),
            Event::DeviceOnline { device, online } => (
                methods::DEVICE_ONLINE,
                json!({"device": device, "online": online}),
            ),
            Event::BatteryChanged { device, battery } => (
                methods::BATTERY_CHANGED,
                json!({"device": device, "battery": battery}),
            ),
            Event::SettingChanged {
                device,
                setting,
                value,
            } => (
                methods::SETTING_CHANGED,
                json!({"device": device, "setting": setting, "value": value}),
            ),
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
        let params = params.clone();
        let event = match method.as_str() {
            methods::DEVICE_ADDED => Event::DeviceAdded(serde_json::from_value(params).ok()?),
            methods::DEVICE_REMOVED => {
                let p: DeviceParams = serde_json::from_value(params).ok()?;
                Event::DeviceRemoved { device: p.device }
            }
            methods::DEVICE_ONLINE => {
                let p: OnlineParams = serde_json::from_value(params).ok()?;
                Event::DeviceOnline {
                    device: p.device,
                    online: p.online,
                }
            }
            methods::BATTERY_CHANGED => {
                let p: BatteryParams = serde_json::from_value(params).ok()?;
                Event::BatteryChanged {
                    device: p.device,
                    battery: p.battery,
                }
            }
            methods::SETTING_CHANGED => {
                let p: WriteParams = serde_json::from_value(params).ok()?;
                Event::SettingChanged {
                    device: p.device,
                    setting: p.setting,
                    value: p.value,
                }
            }
            _ => return None,
        };
        Some(event)
    }
}

#[derive(Deserialize)]
struct OnlineParams {
    device: String,
    online: bool,
}

#[derive(Deserialize)]
struct BatteryParams {
    device: String,
    battery: Option<Battery>,
}
