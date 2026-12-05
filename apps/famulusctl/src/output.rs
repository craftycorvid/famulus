// SPDX-License-Identifier: GPL-3.0-or-later
//! How famulusctl prints things.

use famulus_ipc::Event;
use famulus_model::DeviceStatus;

/// The `list` table: id, kind, online state, battery and name.
pub fn table(devices: &[DeviceStatus]) -> String {
    let _ = devices;
    todo!("output::table")
}

/// One `watch` line per event.
pub fn event_line(event: &Event) -> String {
    let _ = event;
    todo!("output::event_line")
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
