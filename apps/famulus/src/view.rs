// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window shows, as plain data: tested without a display.

use crate::session::Update;
use famulus_model::HidInterface;

#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub status: String,
    pub connected: bool,
    /// Offer "Try again": only once an attempt has failed or the daemon has gone.
    pub can_retry: bool,
    pub devices: Vec<HidInterface>,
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
            Update::Added(device) => match self.devices.iter_mut().find(|d| d.id == device.id) {
                Some(known) => *known = device,
                None => self.devices.push(device),
            },
            Update::Removed(id) => self.devices.retain(|d| d.id != id),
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

    /// A new attempt is starting.
    pub fn retrying(&mut self) {
        *self = View::default();
    }
}

/// A device's two lines in the list: its name, then its id and usage.
pub fn row_text(d: &HidInterface) -> (String, String) {
    // Many products already start with their maker's name.
    let name = if d.product.starts_with(&d.manufacturer) {
        d.product.clone()
    } else {
        format!("{} {}", d.manufacturer, d.product)
            .trim()
            .to_owned()
    };
    let name = if name.is_empty() {
        "(unnamed)".into()
    } else {
        name
    };
    (
        name,
        format!("{} · usage {:04x}:{:04x}", d.id, d.usage_page, d.usage),
    )
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
