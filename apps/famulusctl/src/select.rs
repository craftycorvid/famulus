// SPDX-License-Identifier: GPL-3.0-or-later
//! Which device `<dev>` means: an id, a unique id prefix, or a fragment of
//! the device's name in any case.

use famulus_model::DeviceStatus;

#[derive(Debug, PartialEq)]
pub enum Miss<'a> {
    Nothing,
    /// More than one device matches; they're listed for the user.
    Ambiguous(Vec<&'a DeviceStatus>),
}

pub fn select<'a>(devices: &'a [DeviceStatus], query: &str) -> Result<&'a DeviceStatus, Miss<'a>> {
    let _ = (devices, query);
    todo!("select")
}

#[cfg(test)]
#[path = "select_tests.rs"]
mod tests;
