// SPDX-License-Identifier: GPL-3.0-or-later
//! The context a session's methods get.

use famulus_drivers::{Cx, DriverError, SessionEvent};
use famulus_hid::TransportError;
use famulus_hid::testing::FakeTransport;
use std::collections::VecDeque;
use std::time::Duration;

#[test]
fn a_cx_collects_events_and_unmatched_reports() {
    let mut fake = FakeTransport::new().expect(&[0x10], &[&[0x20], &[0x11, 0x05]]);
    let (mut events, mut unmatched) = (Vec::new(), VecDeque::new());
    let mut cx = Cx::new(&mut fake, &mut events, &mut unmatched);
    let reply = cx
        .exchange(&[0x10], Duration::from_millis(10), &|r| r[0] == 0x11)
        .unwrap();
    assert_eq!(reply, [0x11, 0x05]);
    cx.emit(SessionEvent::Gone { key: "k".into() });
    assert_eq!(events, [SessionEvent::Gone { key: "k".into() }]);
    assert_eq!(unmatched, [vec![0x20]]);
    fake.assert_done();
}

#[test]
fn transport_errors_become_driver_errors() {
    assert_eq!(
        DriverError::from(TransportError::Gone),
        DriverError::Offline
    );
    match DriverError::from(TransportError::Timeout) {
        DriverError::Rejected(reason) => assert!(reason.contains("didn't answer"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        DriverError::from(TransportError::Io("broken pipe".into())),
        DriverError::Rejected("broken pipe".into())
    );
}

#[test]
fn real_hardware_has_no_drivers_until_m1s_next_specs() {
    assert!(famulus_drivers::all().is_empty());
}
