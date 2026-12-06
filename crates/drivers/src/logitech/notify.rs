// SPDX-License-Identifier: GPL-3.0-or-later
//! Changes made on the device: the notifications Solaar takes as a setting
//! changing, and the setting and value each gives.
//!
//! Ported from Solaar 1.1.20: logitech_receiver/notifications.py (the
//! backlight, wheel, onboard profiles and brightness notifications) and
//! settings_templates.py (`profile_change`). Solaar: Copyright (C) 2012-2013
//! Daniel Pavel, and contributors; GPL-2.0-or-later.

use super::channel::Channel;
use super::hidpp::Error;
use serde_json::Value;

/// The setting a notification from `feature` says the device changed, and
/// its new value, as Solaar's notifications give them; `None` if it says
/// nothing of the kind.
pub fn setting_change(
    _ch: &mut dyn Channel,
    _feature: u16,
    _address: u8,
    _data: &[u8],
) -> Result<Option<(&'static str, Value)>, Error> {
    todo!()
}
