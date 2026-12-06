// SPDX-License-Identifier: GPL-3.0-or-later
//! The Logitech driver against fake transports (m1-logitech criterion 7).

use famulus_devicedb::logitech::DeviceType;
use famulus_drivers::logitech::discovery::{descriptor_kind, device_kind, slug};
use famulus_model::DeviceKind;

// Keys and kinds

#[test]
fn a_key_is_the_model_name_slugged_without_logitech() {
    assert_eq!(slug("PRO X 2 DEX"), "pro-x-2-dex");
    assert_eq!(
        slug("PRO X Wireless Gaming Headset"),
        "pro-x-wireless-gaming-headset"
    );
    assert_eq!(slug("Logitech PRO Gaming Keyboard"), "pro-gaming-keyboard");
    assert_eq!(
        slug("Marathon Mouse M705 (M-R0009)"),
        "marathon-mouse-m705-m-r0009"
    );
    assert_eq!(slug("  G502 X  PLUS!! "), "g502-x-plus");
    assert_eq!(slug("LogitechPad"), "logitechpad", "only the word Logitech");
}

#[test]
fn mice_trackballs_and_touchpads_are_mice_and_so_on() {
    for (solaar, kind) in [
        ("mouse", DeviceKind::Mouse),
        ("trackball", DeviceKind::Mouse),
        ("touchpad", DeviceKind::Mouse),
        ("keyboard", DeviceKind::Keyboard),
        ("numpad", DeviceKind::Keyboard),
        ("headset", DeviceKind::Headset),
        ("presenter", DeviceKind::Other),
        ("remote control", DeviceKind::Other),
        ("receiver", DeviceKind::Other),
    ] {
        assert_eq!(device_kind(solaar), kind, "{solaar}");
    }
    assert_eq!(descriptor_kind(DeviceType::Trackball), DeviceKind::Mouse);
    assert_eq!(descriptor_kind(DeviceType::Numpad), DeviceKind::Keyboard);
    assert_eq!(descriptor_kind(DeviceType::Headset), DeviceKind::Headset);
    assert_eq!(descriptor_kind(DeviceType::Gamepad), DeviceKind::Other);
}
