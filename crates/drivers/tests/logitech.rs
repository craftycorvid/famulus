// SPDX-License-Identifier: GPL-3.0-or-later
//! The Logitech driver against fake transports (m1-logitech criterion 7).

use famulus_devicedb::logitech::{DeviceType, ReceiverFamily};
use famulus_drivers::logitech::channel::{Channel, FeatureTable};
use famulus_drivers::logitech::discovery::{descriptor_kind, device_kind, slug};
use famulus_drivers::logitech::hidpp::Error;
use famulus_drivers::logitech::receiver;
use famulus_model::DeviceKind;

/// A channel that answers every request with the same error, counting them.
struct Failing {
    error: Error,
    sent: usize,
    table: FeatureTable,
}

impl Failing {
    fn new(error: Error) -> Self {
        Self {
            error,
            sent: 0,
            table: FeatureTable::new(),
        }
    }
}

impl Channel for Failing {
    fn feature(&mut self, _: u16, _: u8, _: &[u8]) -> Result<Vec<u8>, Error> {
        self.sent += 1;
        Err(self.error.clone())
    }

    fn register(&mut self, _: u8, _: u8, _: &[u8]) -> Result<Vec<u8>, Error> {
        self.sent += 1;
        Err(self.error.clone())
    }

    fn table(&self) -> &FeatureTable {
        &self.table
    }

    fn table_mut(&mut self) -> &mut FeatureTable {
        &mut self.table
    }
}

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

// Receivers

#[test]
fn a_receiver_that_doesnt_answer_starts_with_nothing_paired() {
    // Solaar reads a request that times out as no answer, and carries on.
    let mut ch = Failing::new(Error::Timeout);
    let started = receiver::start(&mut ch, ReceiverFamily::Lightspeed, None, &|_| false).unwrap();
    assert_eq!(started.max_devices, 1);
    assert_eq!(started.flags, None);
    assert!(started.paired.is_empty());
    assert!(ch.sent >= 5, "every start request is still sent");
}

#[test]
fn a_receiver_that_is_gone_fails_its_start_at_once() {
    let mut ch = Failing::new(Error::Gone);
    let result = receiver::start(&mut ch, ReceiverFamily::Unifying, None, &|_| false);
    assert_eq!(result, Err(Error::Gone));
    assert_eq!(ch.sent, 1);
}

#[test]
fn a_link_going_down_on_a_receiver_that_is_gone_fails() {
    let mut ch = Failing::new(Error::Gone);
    let down = famulus_hid::from_hex("100141 0c 42b840".replace(' ', "").as_str()).unwrap();
    assert_eq!(receiver::connection(&mut ch, &down), Err(Error::Gone));
    let mut ch = Failing::new(Error::Timeout);
    let event = receiver::connection(&mut ch, &down).unwrap().unwrap();
    assert_eq!(
        event.link,
        receiver::Link::Down,
        "a pending flag left unset doesn't matter"
    );
}
