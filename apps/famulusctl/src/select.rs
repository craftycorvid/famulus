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
    if let Some(device) = devices.iter().find(|d| d.info.id == query) {
        return Ok(device);
    }
    let lower = query.to_lowercase();
    let rules: [&dyn Fn(&DeviceStatus) -> bool; 2] = [&|d| d.info.id.starts_with(query), &|d| {
        d.info.name.to_lowercase().contains(&lower)
    }];
    for rule in rules {
        let matches: Vec<&DeviceStatus> = devices.iter().filter(|d| rule(d)).collect();
        match matches.as_slice() {
            [] => continue,
            [device] => return Ok(device),
            _ => return Err(Miss::Ambiguous(matches)),
        }
    }
    Err(Miss::Nothing)
}

#[cfg(test)]
#[path = "select_tests.rs"]
mod tests;
