// SPDX-License-Identifier: GPL-3.0-or-later
//! How famulusctl prints things.

use famulus_ipc::Event;
use famulus_model::{Battery, DeviceKind, DeviceStatus, Snapshot};

/// The `list` table: id, kind, online state, battery and name.
pub fn table(devices: &[DeviceStatus]) -> String {
    if devices.is_empty() {
        return "No devices.\n".into();
    }
    let rows: Vec<[String; 5]> = devices
        .iter()
        .map(|d| {
            let mut name = d.info.name.clone();
            if let Some(via) = &d.info.via {
                name += &format!(" (via {via})");
            }
            [
                d.info.id.clone(),
                kind(d.info.kind).into(),
                if d.online { "online" } else { "offline" }.into(),
                battery(d.battery.as_ref()),
                name,
            ]
        })
        .collect();
    let header = ["ID", "KIND", "STATE", "BATTERY", "NAME"].map(String::from);
    let mut widths = header.clone().map(|h| h.len());
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let mut out = String::new();
    for row in std::iter::once(&header).chain(&rows) {
        let mut line = String::new();
        for (i, (cell, width)) in row.iter().zip(widths).enumerate() {
            if i + 1 == row.len() {
                line += cell;
            } else {
                line += &format!("{cell:width$}  ");
            }
        }
        out += line.trim_end();
        out.push('\n');
    }
    out
}

/// One `watch` line per event.
pub fn event_line(event: &Event) -> String {
    match event {
        Event::DeviceAdded(d) => format!("added    {}  {}", d.info.id, d.info.name),
        Event::DeviceRemoved { device } => format!("removed  {device}"),
        Event::DeviceOnline { device, online } => {
            format!("{:8} {device}", if *online { "online" } else { "offline" })
        }
        Event::BatteryChanged { device, battery: b } => {
            format!("battery  {device}  {}", battery(b.as_ref()))
        }
        Event::SettingChanged {
            device,
            setting,
            value,
        } => format!("setting  {device}  {setting} = {value}"),
    }
}

pub fn kind(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Mouse => "mouse",
        DeviceKind::Keyboard => "keyboard",
        DeviceKind::Headset => "headset",
        DeviceKind::Receiver => "receiver",
        DeviceKind::Other => "other",
    }
}

/// A battery, or `-` when it's unknown.
pub fn battery(battery: Option<&Battery>) -> String {
    battery.map_or_else(|| "-".into(), Battery::summary)
}

/// `show`: the device, then its settings by group, each with its value,
/// what it accepts and any notes.
pub fn show(snapshot: &Snapshot) -> String {
    let _ = snapshot;
    todo!("output::show")
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
