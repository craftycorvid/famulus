// SPDX-License-Identifier: GPL-3.0-or-later
//! The context a session's methods get.

use famulus_drivers::{Cx, DriverError, SessionEvent};
use famulus_hid::TransportError;
use famulus_hid::testing::FakeTransport;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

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

/// Records each read's deadline; has one report to read.
struct Deadlines(Vec<Instant>, Vec<Vec<u8>>);

impl famulus_hid::Transport for Deadlines {
    fn write(&mut self, _report: &[u8]) -> Result<(), TransportError> {
        Ok(())
    }
    fn write_feature(&mut self, _report: &[u8]) -> Result<(), TransportError> {
        Ok(())
    }
    fn read(&mut self, deadline: Instant) -> Result<Vec<u8>, TransportError> {
        self.0.push(deadline);
        self.1.pop().ok_or(TransportError::Timeout)
    }
}

#[test]
fn exchange_until_waits_until_the_deadline_it_is_given() {
    let deadline = Instant::now() + Duration::from_secs(1000);
    let mut io = Deadlines(Vec::new(), vec![vec![0x11], vec![0x20]]);
    let (mut events, mut unmatched) = (Vec::new(), VecDeque::new());
    let mut cx = Cx::new(&mut io, &mut events, &mut unmatched);
    assert_eq!(
        cx.exchange_until(&[0x10], deadline, &|r| r[0] == 0x11),
        Ok(vec![0x11])
    );
    assert_eq!(
        cx.exchange_until(&[0x10], deadline, &|r| r[0] == 0x11),
        Err(TransportError::Timeout)
    );
    assert_eq!(io.0, [deadline; 3]);
    assert_eq!(unmatched, [vec![0x20]]);
}
