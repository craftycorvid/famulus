// SPDX-License-Identifier: GPL-3.0-or-later
//! HID++ messages (m1-logitech criterion 7, requests and errors): framing,
//! the software ID, which reply answers which request, errors and timeouts.

use famulus_devicedb::logitech::Protocol;
use famulus_drivers::clock::Clock;
use famulus_drivers::logitech::hidpp::{self, Error, Ping, Request};
use famulus_drivers::{Cx, DriverError};
use famulus_hid::testing::FakeTransport;
use famulus_hid::{Transport, TransportError};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// A clock that stands still.
struct Still(Instant);

impl Clock for Still {
    fn now(&self) -> Instant {
        self.0
    }
    fn sleep(&mut self, _duration: Duration) {}
}

/// A long report: the header, then `data` padded to 20 bytes.
fn long(index: u8, data: &[u8]) -> Vec<u8> {
    let mut report = vec![hidpp::LONG, index];
    report.extend_from_slice(data);
    report.resize(hidpp::LONG_LEN, 0);
    report
}

/// A short report: the header, then `data` padded to 7 bytes.
fn short(index: u8, data: &[u8]) -> Vec<u8> {
    let mut report = vec![hidpp::SHORT, index];
    report.extend_from_slice(data);
    report.resize(hidpp::SHORT_LEN, 0);
    report
}

/// Runs `request` against `fake`; returns the result and the reports that
/// went to notification handling.
fn run(fake: &mut FakeTransport, request: &Request) -> (Result<Vec<u8>, Error>, VecDeque<Vec<u8>>) {
    let (mut events, mut unmatched) = (Vec::new(), VecDeque::new());
    let clock = Still(Instant::now());
    let mut cx = Cx::new(fake, &mut events, &mut unmatched);
    let result = hidpp::request(&mut cx, &clock, request);
    (result, unmatched)
}

fn ping(fake: &mut FakeTransport, index: u8, mark: u8) -> Result<Ping, Error> {
    let (mut events, mut unmatched) = (Vec::new(), VecDeque::new());
    let clock = Still(Instant::now());
    let mut cx = Cx::new(fake, &mut events, &mut unmatched);
    hidpp::ping(&mut cx, &clock, index, mark, false)
}

// Framing

#[test]
fn feature_calls_carry_software_id_0x0c_after_the_function() {
    let r = Request::feature(2, 0x0a, 0x2, &[0x01], false);
    assert_eq!(r.id, 0x0a2c);
    assert_eq!(hidpp::SOFTWARE_ID, 0x0c);
    assert_eq!(r.frame(), short(2, &[0x0a, 0x2c, 0x01]));
}

#[test]
fn register_requests_carry_no_software_id() {
    let r = Request::register(hidpp::DIRECT, 0x81, 0x02, &[]);
    assert_eq!(r.id, 0x8102);
    assert_eq!(r.frame(), [0x10, 0xff, 0x81, 0x02, 0, 0, 0]);
}

#[test]
fn a_request_goes_long_when_asked_or_when_its_parameters_dont_fit() {
    let fits = Request::feature(1, 0x05, 0x1, &[1, 2, 3], false);
    assert_eq!(fits.frame(), short(1, &[0x05, 0x1c, 1, 2, 3]));
    let more = Request::feature(1, 0x05, 0x1, &[1, 2, 3, 4], false);
    assert_eq!(more.frame(), long(1, &[0x05, 0x1c, 1, 2, 3, 4]));
    let asked = Request::feature(1, 0x05, 0x1, &[], true);
    assert_eq!(asked.frame(), long(1, &[0x05, 0x1c]));
    assert_eq!(asked.frame().len(), 20);
}

#[test]
fn a_long_register_write_is_always_long() {
    let r = Request::register(hidpp::DIRECT, 0x82, 0xb2, &[0x01]);
    assert_eq!(r.frame(), long(0xff, &[0x82, 0xb2, 0x01]));
}

// Matching replies

#[test]
fn a_reply_is_matched_by_index_feature_function_and_software_id() {
    let request = Request::feature(1, 0x05, 0x1, &[], true);
    let others = [
        long(2, &[0x05, 0x1c, 0xaa]), // another device
        long(1, &[0x06, 0x1c, 0xaa]), // another feature
        long(1, &[0x05, 0x2c, 0xaa]), // another function
        long(1, &[0x05, 0x1b, 0xaa]), // Solaar's
        long(1, &[0x05, 0x11, 0xaa]), // the kernel's
        long(1, &[0x05, 0x10, 0xaa]), // a notification
    ];
    let mine = long(1, &[0x05, 0x1c, 0x42, 0x43]);
    let mut replies: Vec<&[u8]> = others.iter().map(Vec::as_slice).collect();
    replies.push(&mine);
    let mut fake = FakeTransport::new().expect(&request.frame(), &replies);
    let (result, unmatched) = run(&mut fake, &request);
    let data = result.expect("answered");
    assert_eq!(&data[..2], [0x42, 0x43]);
    assert_eq!(data.len(), 16, "a long reply's data after its header");
    assert_eq!(unmatched, others, "everything else is a notification");
    fake.assert_done();
}

#[test]
fn a_very_long_reply_answers_too() {
    let request = Request::feature(1, 0x05, 0x1, &[], true);
    let mut reply = vec![hidpp::VERY_LONG, 1, 0x05, 0x1c, 0x42];
    reply.resize(hidpp::VERY_LONG_LEN, 0);
    let mut fake = FakeTransport::new().expect(&request.frame(), &[&reply]);
    let data = run(&mut fake, &request).0.unwrap();
    assert_eq!(
        data.len(),
        60,
        "64 bytes less the report ID, index and header"
    );
    assert_eq!(data[0], 0x42);
}

#[test]
fn a_late_reply_to_an_earlier_request_is_skipped() {
    let first = Request::feature(1, 0x05, 0x1, &[], true);
    let second = Request::feature(1, 0x05, 0x2, &[], true);
    let late = long(1, &[0x05, 0x1c, 0x01]);
    let answer = long(1, &[0x05, 0x2c, 0x02]);
    let mut fake = FakeTransport::new()
        .expect(&first.frame(), &[])
        .expect(&second.frame(), &[&late, &answer]);
    assert_eq!(run(&mut fake, &first).0, Err(Error::Timeout));
    let (result, unmatched) = run(&mut fake, &second);
    assert_eq!(result.unwrap()[0], 0x02);
    assert_eq!(unmatched, [late]);
}

#[test]
fn a_receiver_answers_on_index_0xff_or_0x00() {
    let request = Request::feature(hidpp::DIRECT, 0x01, 0x0, &[], true);
    let reply = long(0x00, &[0x01, 0x0c, 0x07]);
    let mut fake = FakeTransport::new().expect(&request.frame(), &[&reply]);
    assert_eq!(run(&mut fake, &request).0.unwrap()[0], 0x07);
}

#[test]
fn two_receiver_register_reads_must_echo_their_first_parameter() {
    // Pairing information (0x83b5) and firmware (0x81f1) answer per slot.
    let request = Request::register(hidpp::DIRECT, 0x83, 0xb5, &[0x20]);
    let other_slot = long(0xff, &[0x83, 0xb5, 0x21, 0x99]);
    let mine = long(0xff, &[0x83, 0xb5, 0x20, 0x08]);
    let mut fake = FakeTransport::new().expect(&request.frame(), &[&other_slot, &mine]);
    let data = run(&mut fake, &request).0.unwrap();
    assert_eq!(&data[..2], [0x20, 0x08]);
}

// Errors

#[test]
fn a_hid_pp_2_0_error_reply_refuses_the_request_by_name() {
    let request = Request::feature(1, 0x05, 0x1, &[], true);
    let error = long(1, &[0xff, 0x05, 0x1c, 0x02]);
    let mut fake = FakeTransport::new().expect(&request.frame(), &[&error]);
    let result = run(&mut fake, &request).0;
    assert_eq!(result, Err(Error::Refused("invalid argument".into())));
    assert_eq!(
        DriverError::from(result.unwrap_err()),
        DriverError::Rejected("invalid argument".into())
    );

    let unknown = long(1, &[0xff, 0x05, 0x1c, 0x2a]);
    let mut fake = FakeTransport::new().expect(&request.frame(), &[&unknown]);
    match run(&mut fake, &request).0 {
        Err(Error::Refused(name)) => assert!(name.contains("2a"), "{name}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_error_reply_to_another_request_is_a_notification() {
    let request = Request::feature(1, 0x05, 0x1, &[], true);
    let theirs = long(1, &[0xff, 0x05, 0x1b, 0x02]);
    let mine = long(1, &[0x05, 0x1c, 0x01]);
    let mut fake = FakeTransport::new().expect(&request.frame(), &[&theirs, &mine]);
    let (result, unmatched) = run(&mut fake, &request);
    assert!(result.is_ok());
    assert_eq!(unmatched, [theirs]);
}

#[test]
fn an_unreachable_device_is_offline() {
    let request = Request::feature(1, 0x05, 0x1, &[], true);
    for code in [0x08, 0x09] {
        // The receiver answers for its device, in HID++ 1.0.
        let error = short(1, &[0x8f, 0x05, 0x1c, code]);
        let mut fake = FakeTransport::new().expect(&request.frame(), &[&error]);
        let result = run(&mut fake, &request).0;
        assert_eq!(result, Err(Error::Unreachable), "{code:#x}");
        assert_eq!(DriverError::from(Error::Unreachable), DriverError::Offline);
    }
}

#[test]
fn any_other_hid_pp_1_0_error_refuses_the_request_by_name() {
    let request = Request::register(hidpp::DIRECT, 0x81, 0x02, &[]);
    let error = short(0xff, &[0x8f, 0x81, 0x02, 0x02]);
    let mut fake = FakeTransport::new().expect(&request.frame(), &[&error]);
    assert_eq!(
        run(&mut fake, &request).0,
        Err(Error::Refused("invalid address".into()))
    );
}

#[test]
fn no_answer_is_a_timeout_the_device_did_not_answer() {
    let request = Request::feature(1, 0x05, 0x1, &[], true);
    let mut fake = FakeTransport::new().expect(&request.frame(), &[]);
    assert_eq!(run(&mut fake, &request).0, Err(Error::Timeout));
    match DriverError::from(Error::Timeout) {
        DriverError::Rejected(reason) => assert!(reason.contains("didn't answer"), "{reason}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_gone_interface_is_offline() {
    assert_eq!(DriverError::from(Error::Gone), DriverError::Offline);
}

// Timeouts

/// Records the deadline of every read, and has nothing to read.
#[derive(Default)]
struct Deadlines(Vec<Instant>);

impl Transport for Deadlines {
    fn write(&mut self, _report: &[u8]) -> Result<(), TransportError> {
        Ok(())
    }
    fn write_feature(&mut self, _report: &[u8]) -> Result<(), TransportError> {
        Ok(())
    }
    fn read(&mut self, deadline: Instant) -> Result<Vec<u8>, TransportError> {
        self.0.push(deadline);
        Err(TransportError::Timeout)
    }
}

#[test]
fn timeouts_are_solaars_and_come_from_the_sessions_clock() {
    let start = Instant::now() + Duration::from_secs(1000);
    let clock = Still(start);
    for (request, timeout) in [
        (
            Request::register(hidpp::DIRECT, 0x81, 0x02, &[]),
            Duration::from_millis(900),
        ),
        (
            Request::feature(hidpp::DIRECT, 0x05, 0x1, &[], true),
            Duration::from_millis(900),
        ),
        (
            Request::feature(1, 0x05, 0x1, &[], true),
            Duration::from_secs(4),
        ),
        (
            Request::register(hidpp::DIRECT, 0x83, 0xb5, &[0x20]),
            Duration::from_millis(1800),
        ),
        (
            Request::register(1, 0x83, 0x07, &[]),
            Duration::from_secs(8),
        ),
    ] {
        assert_eq!(request.timeout(), timeout, "{request:?}");
        let mut io = Deadlines::default();
        let (mut events, mut unmatched) = (Vec::new(), VecDeque::new());
        let mut cx = Cx::new(&mut io, &mut events, &mut unmatched);
        assert_eq!(
            hidpp::request(&mut cx, &clock, &request),
            Err(Error::Timeout)
        );
        assert_eq!(io.0, [start + timeout], "{request:?}");
    }
}

// Pings

#[test]
fn a_ping_answer_gives_the_protocol_and_must_carry_its_mark() {
    let request = short(1, &[0x00, 0x1c, 0x00, 0x00, 0x5a]);
    let earlier = short(1, &[0x00, 0x1c, 0x04, 0x05, 0x59]);
    let answer = short(1, &[0x00, 0x1c, 0x04, 0x05, 0x5a]);
    let mut fake = FakeTransport::new().expect(&request, &[&earlier, &answer]);
    assert_eq!(
        ping(&mut fake, 1, 0x5a),
        Ok(Ping::Version(Protocol { major: 4, minor: 5 }))
    );
    fake.assert_done();
}

#[test]
fn ping_errors_say_hid_pp_1_0_unreachable_or_not_paired() {
    let request = short(1, &[0x00, 0x1c, 0x00, 0x00, 0x01]);
    for (code, expected) in [
        (0x01, Ping::Version(Protocol { major: 1, minor: 0 })),
        (0x04, Ping::Unreachable),
        (0x09, Ping::Unreachable),
        (0x08, Ping::NoSuchDevice),
    ] {
        let error = short(1, &[0x8f, 0x00, 0x1c, code]);
        let mut fake = FakeTransport::new().expect(&request, &[&error]);
        assert_eq!(ping(&mut fake, 1, 0x01), Ok(expected), "{code:#x}");
    }
}

#[test]
fn a_ping_nobody_answers_is_unreachable() {
    let request = short(1, &[0x00, 0x1c, 0x00, 0x00, 0x07]);
    let mut fake = FakeTransport::new().expect(&request, &[]);
    assert_eq!(ping(&mut fake, 1, 0x07), Ok(Ping::Unreachable));
}
