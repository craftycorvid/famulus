// SPDX-License-Identifier: GPL-3.0-or-later
//! How famulusctl prints things.

use famulus_ipc::Event;
use famulus_model::HidInterface;

fn usage(d: &HidInterface) -> String {
    format!("{:04x}:{:04x}", d.usage_page, d.usage)
}

fn name(d: &HidInterface) -> String {
    // Many products already start with their maker's name.
    let name = if d.product.starts_with(&d.manufacturer) {
        d.product.clone()
    } else {
        format!("{} {}", d.manufacturer, d.product)
            .trim()
            .to_owned()
    };
    if name.is_empty() {
        "(unnamed)".into()
    } else {
        name
    }
}

/// The `list` table: id, usage page:usage, and the device's name.
pub fn table(devices: &[HidInterface]) -> String {
    if devices.is_empty() {
        return "No supported devices.\n".into();
    }
    let width = devices
        .iter()
        .map(|d| d.id.len())
        .max()
        .unwrap_or(0)
        .max("ID".len());
    let mut out = format!("{:width$}  {:9}  DEVICE\n", "ID", "USAGE");
    for d in devices {
        out += &format!("{:width$}  {}  {}\n", d.id, usage(d), name(d));
    }
    out
}

/// One `watch` line per event.
pub fn event_line(event: &Event) -> String {
    match event {
        Event::DeviceAdded(d) => format!("added    {}  {}  {}", d.id, usage(d), name(d)),
        Event::DeviceRemoved { id } => format!("removed  {id}"),
    }
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
