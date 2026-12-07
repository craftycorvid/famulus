// SPDX-License-Identifier: GPL-3.0-or-later
//! Famulus IPC, protocol 1.
//!
//! Clients and `famulusd` exchange JSON-RPC 2.0 objects, one per line, over a
//! local socket: a Unix socket in a private directory on Linux and macOS, a
//! per-user named pipe on Windows. See `docs/DESIGN.md` §5.3.

mod client;
mod endpoint;
mod framing;
mod message;
mod protocol;
mod transport;

pub use client::{Client, ClientError, Inbound, Incoming, Requester};
pub use endpoint::Endpoint;
pub use framing::LineReader;
pub use message::{Message, RpcError, codes, parse_line};
pub use protocol::{
    Call, ClaimStatus, DeviceParams, Event, HelloParams, HelloResult, InterfaceStatus, PROTOCOL,
    SettingParams, WriteParams, methods, negotiate,
};
pub use transport::{Connection, Listener, Stream, connect, listen};
