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

const BACKLIGHT2: u16 = 0x1982;
const HIRES_WHEEL: u16 = 0x2121;
const BRIGHTNESS_CONTROL: u16 = 0x8040;
const ONBOARD_PROFILES: u16 = 0x8100;

/// The setting a notification from `feature` says the device changed, and
/// its new value, as Solaar's notifications give them; `None` if it says
/// nothing of the kind.
///
/// On a profile switch Solaar also reports the DPI and report rate the
/// new profile holds, and on a DPI button the DPI, from the profiles'
/// contents. Famulus doesn't read those, so it reports the switch alone,
/// and nothing for a DPI button.
pub fn setting_change(
    ch: &mut dyn Channel,
    feature: u16,
    address: u8,
    data: &[u8],
) -> Result<Option<(&'static str, Value)>, Error> {
    let byte = |i: usize| data.get(i).copied().unwrap_or(0);
    let word = |i: usize| u16::from_be_bytes([byte(i), byte(i + 1)]);
    Ok(match (feature, address) {
        (BACKLIGHT2, 0x00) => Some(("backlight_level", byte(1).into())),
        // Solaar skips unusual ratchet values.
        (HIRES_WHEEL, 0x10) if byte(0) < 2 => {
            let ratcheted = if byte(0) == 0 { 1 } else { 2 };
            Some(("scroll-ratchet", ratcheted.into()))
        }
        // `profile_change`, for a sector: 0 is none.
        (ONBOARD_PROFILES, 0x00) if word(0) != 0 => Some(("onboard_profiles", word(0).into())),
        (BRIGHTNESS_CONTROL, 0x00) => Some(("brightness_control", word(0).into())),
        // Switched off, or on: then the brightness is read.
        (BRIGHTNESS_CONTROL, 0x10) => {
            let brightness = if byte(0) & 0x01 == 0 {
                0
            } else {
                let reply = ch.feature(BRIGHTNESS_CONTROL, 1, &[])?;
                let [hi, lo, ..] = reply[..] else {
                    return Err(Error::Invalid("the brightness is cut short".into()));
                };
                u16::from_be_bytes([hi, lo])
            };
            Some(("brightness_control", brightness.into()))
        }
        _ => None,
    })
}
