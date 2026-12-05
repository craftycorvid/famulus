// SPDX-License-Identifier: GPL-3.0-or-later
//! A blocking client, for `famulusctl`, the UI and tests.

use crate::endpoint::Endpoint;
use crate::framing::LineReader;
use crate::message::{Message, RpcError, parse_line};
use crate::protocol::{Event, HelloParams, HelloResult, PROTOCOL, methods};
use crate::transport::{Connection, connect};
use famulus_model::HidInterface;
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

    pub fn devices(&mut self) -> Result<Vec<HidInterface>, ClientError> {
        let result = self.call(methods::DEVICES_LIST, Value::Null)?;
        serde_json::from_value(result).map_err(|e| ClientError::Protocol(e.to_string()))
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
        let line = self.lines.next_line()?.ok_or_else(|| {
            ClientError::Io(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the daemon closed the connection",
            ))
        })?;
        parse_line(&line).map_err(|e| ClientError::Protocol(e.to_string()))
    }
}
