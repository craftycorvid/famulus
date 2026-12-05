// SPDX-License-Identifier: GPL-3.0-or-later
//! One connection to the daemon, from hello to hang-up, as a stream of updates.
//!
//! Runs on a background thread and blocks on the socket: no polling.

use famulus_ipc::{Client, ClientError, Endpoint, Event};
use famulus_model::{Battery, DeviceStatus};
use std::io::ErrorKind;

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
    /// Always the last update of a session, with the reason.
    Disconnected(String),
}

/// Connects, subscribes, lists, then follows events until the connection ends.
pub fn run(endpoint: &Endpoint, sink: &mut dyn FnMut(Update)) {
    let reason = follow(endpoint, sink);
    sink(Update::Disconnected(reason));
}

/// Returns why the session ended.
fn follow(endpoint: &Endpoint, sink: &mut dyn FnMut(Update)) -> String {
    let (mut client, hello) = match Client::connect(endpoint, "famulus") {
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
    // Subscribe before listing, so nothing that changes meanwhile is missed.
    if let Err(e) = client.subscribe() {
        return lost(e);
    }
    match client.devices() {
        Ok(devices) => sink(Update::Devices(devices)),
        Err(e) => return lost(e),
    }
    loop {
        match client.next_event() {
            Ok(Event::DeviceAdded(device)) => sink(Update::Added(device)),
            Ok(Event::DeviceRemoved { device }) => sink(Update::Removed(device)),
            Ok(Event::DeviceOnline { device, online }) => sink(Update::Online { device, online }),
            Ok(Event::BatteryChanged { device, battery }) => {
                sink(Update::Battery { device, battery })
            }
            // Settings have no place in the window until M2's device pages.
            Ok(Event::SettingChanged { .. }) => {}
            Err(e) => return lost(e),
        }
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
