// SPDX-License-Identifier: GPL-3.0-or-later
//! A blocking client, for `famulusctl`, the UI and tests.

use crate::endpoint::Endpoint;
use crate::framing::LineReader;
use crate::message::{Message, RpcError, parse_line};
use crate::protocol::{
    Call, DeviceParams, Event, HelloParams, HelloResult, InterfaceStatus, PROTOCOL, SettingParams,
    WriteParams, methods,
};
use crate::transport::{Connection, connect};
use famulus_model::{DeviceStatus, Snapshot};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fmt;
use std::io::{self, Write};

#[derive(Debug)]
pub enum ClientError {
    /// The connection failed or broke.
    Io(io::Error),
    /// The daemon answered with an error.
    Rpc(RpcError),
    /// The daemon sent something this client can't make sense of.
    Protocol(String),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClientError::Io(e) => write!(f, "{e}"),
            ClientError::Rpc(e) => write!(f, "daemon error: {e}"),
            ClientError::Protocol(e) => write!(f, "protocol error: {e}"),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<io::Error> for ClientError {
    fn from(e: io::Error) -> Self {
        ClientError::Io(e)
    }
}

pub struct Client {
    lines: LineReader<Connection>,
    tx: Connection,
    next_id: u64,
    /// Events that arrived while waiting for a response.
    events: VecDeque<Event>,
}

impl Client {
    /// Connects and says hello. `name` identifies the client in daemon logs.
    pub fn connect(endpoint: &Endpoint, name: &str) -> Result<(Client, HelloResult), ClientError> {
        let conn = Connection::new(connect(endpoint)?);
        let mut client = Client {
            lines: LineReader::new(conn.clone()),
            tx: conn,
            next_id: 0,
            events: VecDeque::new(),
        };
        let hello = HelloParams {
            client: name.into(),
            protocol: PROTOCOL,
        };
        let result = client.call(methods::HELLO, json!(hello))?;
        let hello =
            serde_json::from_value(result).map_err(|e| ClientError::Protocol(e.to_string()))?;
        Ok((client, hello))
    }

    /// Sends a request and waits for its response.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, ClientError> {
        self.next_id += 1;
        let id = json!(self.next_id);
        let request = Message::Request {
            id: id.clone(),
            method: method.into(),
            params,
        };
        self.tx.write_all(request.to_line().as_bytes())?;
        loop {
            match self.read_message()? {
                Message::Response { id: got, result } if got == id => {
                    return result.map_err(ClientError::Rpc);
                }
                message @ Message::Notification { .. } => {
                    self.events.extend(Event::from_message(&message))
                }
                other => {
                    return Err(ClientError::Protocol(format!(
                        "unexpected message {other:?}"
                    )));
                }
            }
        }
    }

    /// Sends a typed request.
    pub fn request(&mut self, call: &Call) -> Result<Value, ClientError> {
        let (method, params) = call.to_request();
        self.call(method, params)
    }

    fn typed<T: DeserializeOwned>(&mut self, call: &Call) -> Result<T, ClientError> {
        let result = self.request(call)?;
        serde_json::from_value(result).map_err(|e| ClientError::Protocol(e.to_string()))
    }

    pub fn devices(&mut self) -> Result<Vec<DeviceStatus>, ClientError> {
        self.typed(&Call::DevicesList)
    }

    pub fn snapshot(&mut self, device: &str) -> Result<Snapshot, ClientError> {
        self.typed(&Call::DeviceSnapshot(DeviceParams {
            device: device.into(),
        }))
    }

    /// A fresh read from the device (a write-only setting's last-written value).
    pub fn read(&mut self, device: &str, setting: &str) -> Result<Value, ClientError> {
        self.request(&Call::SettingRead(SettingParams {
            device: device.into(),
            setting: setting.into(),
        }))
    }

    /// Writes a value; returns the value the device accepted.
    pub fn write(
        &mut self,
        device: &str,
        setting: &str,
        value: Value,
    ) -> Result<Value, ClientError> {
        self.request(&Call::SettingWrite(WriteParams {
            device: device.into(),
            setting: setting.into(),
            value,
        }))
    }

    /// The driver's report on a device, as JSON.
    pub fn probe(&mut self, device: &str) -> Result<Value, ClientError> {
        self.request(&Call::DeviceProbe(DeviceParams {
            device: device.into(),
        }))
    }

    pub fn interfaces(&mut self) -> Result<Vec<InterfaceStatus>, ClientError> {
        self.typed(&Call::InterfacesList)
    }

    /// Asks for events; read them with [`Client::next_event`].
    pub fn subscribe(&mut self) -> Result<(), ClientError> {
        self.call(methods::EVENTS_SUBSCRIBE, Value::Null).map(drop)
    }

    /// Blocks until the next event.
    pub fn next_event(&mut self) -> Result<Event, ClientError> {
        if let Some(event) = self.events.pop_front() {
            return Ok(event);
        }
        loop {
            if let Some(event) = Event::from_message(&self.read_message()?) {
                return Ok(event);
            }
        }
    }

    fn read_message(&mut self) -> Result<Message, ClientError> {
        read_message(&mut self.lines)
    }

    /// Splits the client in two, for a caller that sends requests from one
    /// thread and reads replies and events on another: requests go out without
    /// waiting, and each reply names its request's id. Events already read
    /// come first.
    pub fn split(self) -> (Requester, Inbound) {
        (
            Requester {
                tx: self.tx,
                next_id: self.next_id,
            },
            Inbound {
                lines: self.lines,
                events: self.events,
            },
        )
    }
}

/// The sending half of a split [`Client`].
pub struct Requester {
    tx: Connection,
    next_id: u64,
}

impl Requester {
    /// Sends a request without waiting for its reply; returns its id.
    pub fn send(&mut self, call: &Call) -> io::Result<u64> {
        self.next_id += 1;
        let (method, params) = call.to_request();
        let request = Message::Request {
            id: json!(self.next_id),
            method: method.into(),
            params,
        };
        self.tx.write_all(request.to_line().as_bytes())?;
        Ok(self.next_id)
    }
}

/// What a split client receives.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// The reply to the request with this id.
    Reply {
        id: u64,
        result: Result<Value, RpcError>,
    },
    Event(Event),
}

/// The receiving half of a split [`Client`].
pub struct Inbound {
    lines: LineReader<Connection>,
    events: VecDeque<Event>,
}

impl Inbound {
    /// Blocks until the next reply or event. Notifications this client
    /// doesn't know are passed over.
    pub fn receive(&mut self) -> Result<Incoming, ClientError> {
        if let Some(event) = self.events.pop_front() {
            return Ok(Incoming::Event(event));
        }
        loop {
            match read_message(&mut self.lines)? {
                Message::Response { id, result } => {
                    let id = id.as_u64().ok_or_else(|| {
                        ClientError::Protocol(format!("a reply to an id we never sent: {id}"))
                    })?;
                    return Ok(Incoming::Reply { id, result });
                }
                message @ Message::Notification { .. } => {
                    if let Some(event) = Event::from_message(&message) {
                        return Ok(Incoming::Event(event));
                    }
                }
                other => {
                    return Err(ClientError::Protocol(format!(
                        "unexpected message {other:?}"
                    )));
                }
            }
        }
    }
}

fn read_message(lines: &mut LineReader<Connection>) -> Result<Message, ClientError> {
    let line = lines.next_line()?.ok_or_else(|| {
        ClientError::Io(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the daemon closed the connection",
        ))
    })?;
    parse_line(&line).map_err(|e| ClientError::Protocol(e.to_string()))
}
