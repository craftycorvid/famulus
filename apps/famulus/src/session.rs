// SPDX-License-Identifier: GPL-3.0-or-later
//! One connection to the daemon, from hello to hang-up, as a stream of updates.
//!
//! The session thread owns the connection. A reader thread forwards what the
//! daemon sends into the session's inbox, and the window posts its requests
//! into the same inbox, so the session never waits on one while the other
//! has something. Requests go out as they come, without waiting for earlier
//! replies, and each reply is matched to its request by id. Nothing polls.

use famulus_ipc::{
    Call, Client, ClientError, DeviceParams, Endpoint, Event, Incoming, RpcError, SettingParams,
    WriteParams,
};
use famulus_model::{Battery, DeviceStatus, Snapshot};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::sync::mpsc::{self, Receiver, Sender};

/// Something the window asks of the daemon.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Snapshot {
        device: String,
    },
    Read {
        device: String,
        setting: String,
    },
    /// `seq` comes back with the reply, so the window knows which write of a
    /// setting it answers.
    Write {
        device: String,
        setting: String,
        value: Value,
        seq: u64,
    },
}

impl Request {
    fn call(&self) -> Call {
        match self {
            Request::Snapshot { device } => Call::DeviceSnapshot(DeviceParams {
                device: device.clone(),
            }),
            Request::Read { device, setting } => Call::SettingRead(SettingParams {
                device: device.clone(),
                setting: setting.clone(),
            }),
            Request::Write {
                device,
                setting,
                value,
                ..
            } => Call::SettingWrite(WriteParams {
                device: device.clone(),
                setting: setting.clone(),
                value: value.clone(),
            }),
        }
    }
}

/// Why a request failed.
#[derive(Debug, Clone, PartialEq)]
pub enum ReqError {
    /// The daemon answered with an error.
    Rpc(RpcError),
    /// The connection ended before the answer came.
    Lost,
    /// The answer made no sense.
    Malformed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    Connected {
        daemon: String,
        version: String,
    },
    Devices(Vec<DeviceStatus>),
    Added(DeviceStatus),
    Removed(String),
    Online {
        device: String,
        online: bool,
    },
    Battery {
        device: String,
        battery: Option<Battery>,
    },
    SettingChanged {
        device: String,
        setting: String,
        value: Value,
    },
    Snapshot {
        device: String,
        result: Result<Snapshot, ReqError>,
    },
    ReadDone {
        device: String,
        setting: String,
        result: Result<Value, ReqError>,
    },
    WriteDone {
        device: String,
        setting: String,
        seq: u64,
        result: Result<Value, ReqError>,
    },
    /// Always the last update of a session, with the reason.
    Disconnected(String),
}

/// What reaches the session thread.
enum Input {
    Request(Request),
    Daemon(Incoming),
    Lost(String),
}

/// Where the window posts requests. Cheap to clone.
#[derive(Clone)]
pub struct Requests(Sender<Input>);

impl Requests {
    /// Posts a request. Its answer comes back as an update; once the session
    /// has ended, nothing comes back.
    pub fn send(&self, request: Request) {
        let _ = self.0.send(Input::Request(request));
    }
}

/// The session's end of the channel: [`run`] takes it.
pub struct Inbox {
    tx: Sender<Input>,
    rx: Receiver<Input>,
}

/// A new session's channel. Requests posted before the session connects are
/// sent once it has.
pub fn channel() -> (Requests, Inbox) {
    let (tx, rx) = mpsc::channel();
    (Requests(tx.clone()), Inbox { tx, rx })
}

/// What a request in flight was.
enum Pending {
    Subscribe,
    List,
    Asked(Request),
}

/// Connects, subscribes, lists, then sends requests and follows events until
/// the connection ends.
pub fn run(endpoint: &Endpoint, inbox: Inbox, sink: &mut dyn FnMut(Update)) {
    let reason = follow(endpoint, inbox, sink);
    sink(Update::Disconnected(reason));
}

/// Returns why the session ended.
fn follow(endpoint: &Endpoint, inbox: Inbox, sink: &mut dyn FnMut(Update)) -> String {
    let (client, hello) = match Client::connect(endpoint, "famulus") {
        Ok(connected) => connected,
        Err(ClientError::Io(e))
            if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) =>
        {
            return "famulusd isn't running".into();
        }
        Err(e) => return format!("Can't talk to famulusd: {e}"),
    };
    sink(Update::Connected {
        daemon: hello.daemon,
        version: hello.version,
    });
    let (mut requester, mut inbound) = client.split();
    let forward = inbox.tx.clone();
    let reader = std::thread::Builder::new()
        .name("session-reader".into())
        .spawn(move || {
            loop {
                match inbound.receive() {
                    Ok(incoming) => {
                        if forward.send(Input::Daemon(incoming)).is_err() {
                            return;
                        }
                    }
                    Err(e) => {
                        let _ = forward.send(Input::Lost(lost(e)));
                        return;
                    }
                }
            }
        });
    if let Err(e) = reader {
        return format!("Can't follow famulusd: {e}");
    }

    let mut pending: BTreeMap<u64, Pending> = BTreeMap::new();
    // Subscribe before listing, so nothing that changes meanwhile is missed.
    // The daemon handles one client's lines in order, so neither waits.
    for (call, what) in [
        (Call::EventsSubscribe, Pending::Subscribe),
        (Call::DevicesList, Pending::List),
    ] {
        match requester.send(&call) {
            Ok(id) => pending.insert(id, what),
            Err(e) => return fail_all(pending, lost(ClientError::Io(e)), sink),
        };
    }
    while let Ok(input) = inbox.rx.recv() {
        match input {
            Input::Request(request) => match requester.send(&request.call()) {
                Ok(id) => {
                    pending.insert(id, Pending::Asked(request));
                }
                Err(e) => {
                    let reason = fail_all(pending, lost(ClientError::Io(e)), sink);
                    sink(failed(request, ReqError::Lost));
                    return reason;
                }
            },
            Input::Daemon(Incoming::Event(event)) => sink(event_update(event)),
            Input::Daemon(Incoming::Reply { id, result }) => match pending.remove(&id) {
                Some(Pending::Subscribe) => {
                    if let Err(e) = result {
                        return fail_all(pending, format!("Can't follow famulusd: {e}"), sink);
                    }
                }
                Some(Pending::List) => match result.map(serde_json::from_value) {
                    Ok(Ok(devices)) => sink(Update::Devices(devices)),
                    Ok(Err(e)) => {
                        return fail_all(pending, format!("Can't list devices: {e}"), sink);
                    }
                    Err(e) => return fail_all(pending, format!("Can't list devices: {e}"), sink),
                },
                Some(Pending::Asked(request)) => sink(answered(request, result)),
                // A reply to nothing we asked: the daemon's mistake, not ours.
                None => {}
            },
            Input::Lost(reason) => return fail_all(pending, reason, sink),
        }
    }
    "famulusd stopped".into()
}

/// Fails every request still waiting, oldest first, and returns `reason`.
fn fail_all(
    pending: BTreeMap<u64, Pending>,
    reason: String,
    sink: &mut dyn FnMut(Update),
) -> String {
    for what in pending.into_values() {
        if let Pending::Asked(request) = what {
            sink(failed(request, ReqError::Lost));
        }
    }
    reason
}

fn answered(request: Request, result: Result<Value, RpcError>) -> Update {
    let result = result.map_err(ReqError::Rpc);
    match request {
        Request::Snapshot { device } => Update::Snapshot {
            device,
            result: result.and_then(|value| {
                serde_json::from_value(value).map_err(|e| ReqError::Malformed(e.to_string()))
            }),
        },
        Request::Read { device, setting } => Update::ReadDone {
            device,
            setting,
            result,
        },
        Request::Write {
            device,
            setting,
            seq,
            ..
        } => Update::WriteDone {
            device,
            setting,
            seq,
            result,
        },
    }
}

fn failed(request: Request, error: ReqError) -> Update {
    match request {
        Request::Snapshot { device } => Update::Snapshot {
            device,
            result: Err(error),
        },
        Request::Read { device, setting } => Update::ReadDone {
            device,
            setting,
            result: Err(error),
        },
        Request::Write {
            device,
            setting,
            seq,
            ..
        } => Update::WriteDone {
            device,
            setting,
            seq,
            result: Err(error),
        },
    }
}

fn event_update(event: Event) -> Update {
    match event {
        Event::DeviceAdded(device) => Update::Added(device),
        Event::DeviceRemoved { device } => Update::Removed(device),
        Event::DeviceOnline { device, online } => Update::Online { device, online },
        Event::BatteryChanged { device, battery } => Update::Battery { device, battery },
        Event::SettingChanged {
            device,
            setting,
            value,
        } => Update::SettingChanged {
            device,
            setting,
            value,
        },
    }
}

fn lost(e: ClientError) -> String {
    match e {
        ClientError::Io(e)
            if matches!(
                e.kind(),
                ErrorKind::UnexpectedEof | ErrorKind::BrokenPipe | ErrorKind::ConnectionReset
            ) =>
        {
            "famulusd stopped".into()
        }
        e => format!("Lost famulusd: {e}"),
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
