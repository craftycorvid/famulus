// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window shows, as plain data: tested without a display.

use crate::session::Update;
use famulus_model::{DeviceKind, DeviceStatus};

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub status: String,
    pub connected: bool,
    /// Offer "Try again": only once an attempt has failed or the daemon has gone.
    pub can_retry: bool,
    pub devices: Vec<DeviceStatus>,
}

impl Default for View {
    fn default() -> Self {
        View {
            status: "Connecting to famulusd…".into(),
            connected: false,
            can_retry: false,
            devices: Vec::new(),
        }
    }
}

impl View {
    pub fn apply(&mut self, update: Update) {
        match update {
            Update::Connected { daemon, version } => {
                self.status = format!("Connected to {daemon} {version}");
                self.connected = true;
                self.can_retry = false;
            }
            Update::Devices(devices) => self.devices = devices,
            Update::Added(device) => {
                match self
                    .devices
                    .iter_mut()
                    .find(|d| d.info.id == device.info.id)
                {
                    Some(known) => *known = device,
                    None => self.devices.push(device),
                }
            }
            Update::Removed(id) => self.devices.retain(|d| d.info.id != id),
            Update::Online { device, online } => {
                if let Some(d) = self.find(&device) {
                    d.online = online;
                    if !online {
                        d.battery = None;
                    }
                }
            }
            Update::Battery { device, battery } => {
                if let Some(d) = self.find(&device) {
                    d.battery = battery;
                }
            }
            // The device pages handle these.
            Update::SettingChanged { .. }
            | Update::Snapshot { .. }
            | Update::ReadDone { .. }
            | Update::WriteDone { .. } => {}
            Update::Disconnected(reason) => {
                *self = View {
                    status: reason,
                    connected: false,
                    can_retry: true,
                    devices: Vec::new(),
                };
            }
        }
    }

    fn find(&mut self, id: &str) -> Option<&mut DeviceStatus> {
        self.devices.iter_mut().find(|d| d.info.id == id)
    }

    /// A new attempt is starting.
    pub fn retrying(&mut self) {
        *self = View::default();
    }
}

/// A device's two lines in the list: its name, then whether it's online and
/// its battery.
pub fn row_text(d: &DeviceStatus) -> (String, String) {
    let kind = match d.info.kind {
        DeviceKind::Mouse => "Mouse",
        DeviceKind::Keyboard => "Keyboard",
        DeviceKind::Headset => "Headset",
        DeviceKind::Receiver => "Receiver",
        DeviceKind::Other => "Device",
    };
    let detail = match (&d.battery, d.online) {
        (_, false) => format!("{kind} · offline"),
        (Some(battery), true) => format!("{kind} · online · battery {}", battery.summary()),
        (None, true) => format!("{kind} · online"),
    };
    (d.info.name.clone(), detail)
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
