// SPDX-License-Identifier: GPL-3.0-or-later
//! The transports a session talks through: the scripted fake, replays of
//! recordings, the recorder, and the worker's port (the hidapi transport
//! minus the device).

use famulus_hid::testing::{FakeTransport, ReplayTransport};
use famulus_hid::{
    Direction, Inbound, Next, Port, RECORDING_WARNING, Recorder, ReportType, Transport,
    TransportError, exchange, from_hex, recording_file_name, to_hex,
};
use famulus_model::HidInterface;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn soon() -> Instant {
    Instant::now() + Duration::from_millis(50)
}

fn iface() -> HidInterface {
    HidInterface {
        id: "1038:1858:3".into(),
        vendor_id: 0x1038,
        product_id: 0x1858,
        interface_number: 3,
        usage_page: 0xffc0,
        usage: 1,
        manufacturer: "SteelSeries".into(),
        product: "Aerox 9 Wireless".into(),
    }
}

#[test]
fn hex_round_trips() {
    assert_eq!(to_hex(&[0x10, 0xff, 0x00, 0x01]), "10ff0001");
    assert_eq!(from_hex("10FF0001").unwrap(), [0x10, 0xff, 0x00, 0x01]);
    assert_eq!(from_hex("").unwrap(), Vec::<u8>::new());
    assert!(from_hex("10f").is_err(), "odd length");
    assert!(from_hex("zz").is_err());
}

// The fake

#[test]
fn a_script_answers_its_expected_reports_and_delivers_input() {
    let mut fake = FakeTransport::new()
        .expect(&[0x10, 0x01], &[&[0x11, 0x01], &[0x11, 0x02]])
        .input(&[0x20, 0x01])
        .expect(&[0x10, 0x02], &[]);
    fake.write(&[0x10, 0x01]).unwrap();
    assert_eq!(fake.read(soon()).unwrap(), [0x11, 0x01]);
    assert_eq!(fake.read(soon()).unwrap(), [0x11, 0x02]);
    assert_eq!(
        fake.read(soon()).unwrap(),
        [0x20, 0x01],
        "the unasked input"
    );
    assert_eq!(fake.read(soon()), Err(TransportError::Timeout));
    fake.write(&[0x10, 0x02]).unwrap();
    fake.assert_done();
}

#[test]
fn unasked_input_arrives_before_the_next_write_is_checked() {
    let mut fake = FakeTransport::new()
        .input(&[0x20, 0x01])
        .expect(&[0x10, 0x01], &[&[0x11]]);
    fake.write(&[0x10, 0x01]).unwrap();
    assert_eq!(fake.read(soon()).unwrap(), [0x20, 0x01]);
    assert_eq!(fake.read(soon()).unwrap(), [0x11]);
    fake.assert_done();
}

#[test]
#[should_panic(expected = "unexpected report 10ff, expected 1001")]
fn an_unexpected_report_fails_the_test() {
    let mut fake = FakeTransport::new().expect(&[0x10, 0x01], &[]);
    let _ = fake.write(&[0x10, 0xff]);
}

#[test]
#[should_panic(expected = "unexpected report 10ff")]
fn a_report_after_the_script_ends_fails_the_test() {
    let mut fake = FakeTransport::new();
    let _ = fake.write(&[0x10, 0xff]);
}

#[test]
#[should_panic(expected = "1002")]
fn a_script_left_unfinished_fails_the_test() {
    let mut fake = FakeTransport::new()
        .expect(&[0x10, 0x01], &[])
        .expect(&[0x10, 0x02], &[]);
    fake.write(&[0x10, 0x01]).unwrap();
    fake.assert_done();
}

// exchange

#[test]
fn a_script_expects_feature_reports_apart_from_output_reports() {
    let mut fake = FakeTransport::new()
        .expect_feature(&[0x00, 0x90], &[&[0x01, 0x22]])
        .expect(&[0x00, 0x90], &[]);
    fake.write_feature(&[0x00, 0x90]).unwrap();
    assert_eq!(fake.read(soon()).unwrap(), [0x01, 0x22]);
    fake.write(&[0x00, 0x90]).unwrap();
    fake.assert_done();
}

#[test]
#[should_panic(expected = "unexpected output report 0090, expected a feature report 0090")]
fn an_output_report_where_a_feature_report_is_expected_fails_the_test() {
    let mut fake = FakeTransport::new().expect_feature(&[0x00, 0x90], &[]);
    let _ = fake.write(&[0x00, 0x90]);
}

#[test]
#[should_panic(expected = "unexpected feature report 0090, expected an output report 0090")]
fn a_feature_report_where_an_output_report_is_expected_fails_the_test() {
    let mut fake = FakeTransport::new().expect(&[0x00, 0x90], &[]);
    let _ = fake.write_feature(&[0x00, 0x90]);
}

#[test]
fn exchange_returns_the_matching_report_and_keeps_the_rest() {
    let mut fake = FakeTransport::new().expect(
        &[0x10, 0x01],
        &[&[0x20, 0xaa], &[0x11, 0x01, 0x05], &[0x20, 0xbb]],
    );
    let mut unmatched = VecDeque::new();
    let reply = exchange(
        &mut fake,
        &[0x10, 0x01],
        Duration::from_millis(100),
        &|r| r.starts_with(&[0x11]),
        &mut unmatched,
    )
    .unwrap();
    assert_eq!(reply, [0x11, 0x01, 0x05]);
    assert_eq!(unmatched, [vec![0x20, 0xaa]], "kept as a notification");
    assert_eq!(
        fake.read(soon()).unwrap(),
        [0x20, 0xbb],
        "not read yet: still there"
    );
}

#[test]
fn exchange_times_out_without_a_match_and_keeps_what_came() {
    let mut fake = FakeTransport::new().expect(&[0x10], &[&[0x20]]);
    let mut unmatched = VecDeque::new();
    let dyn_fake: &mut dyn Transport = &mut fake;
    let err = dyn_fake
        .exchange(
            &[0x10],
            Duration::from_millis(10),
            &|r| r.starts_with(&[0x11]),
            &mut unmatched,
        )
        .unwrap_err();
    assert_eq!(err, TransportError::Timeout);
    assert_eq!(unmatched, [vec![0x20]]);
}

// Replay

const RECORDING: &str = r#"{"famulus_recording":1,"interface":{"id":"1038:1858:3"},"warning":"x"}
{"t_ms":0,"dir":"out","data":"10ff0001"}
{"t_ms":3,"dir":"in","data":"11ff0001aa"}
{"t_ms":9,"dir":"in","data":"20"}

{"t_ms":12,"dir":"out","data":"10ff0002"}
{"t_ms":14,"dir":"in","data":"11ff0002bb"}
"#;

#[test]
fn replay_delivers_recorded_input_after_matching_writes() {
    let mut replay = ReplayTransport::parse(RECORDING).unwrap();
    assert_eq!(
        replay.read(soon()),
        Err(TransportError::Timeout),
        "nothing yet"
    );
    replay.write(&from_hex("10ff0001").unwrap()).unwrap();
    assert_eq!(
        replay.read(soon()).unwrap(),
        from_hex("11ff0001aa").unwrap()
    );
    assert_eq!(replay.read(soon()).unwrap(), [0x20]);
    assert_eq!(replay.read(soon()), Err(TransportError::Timeout));
    assert!(replay.finish().is_err(), "one write still to come");
    replay.write(&from_hex("10ff0002").unwrap()).unwrap();
    assert_eq!(
        replay.read(soon()).unwrap(),
        from_hex("11ff0002bb").unwrap()
    );
    replay.finish().unwrap();
}

#[test]
fn replay_rejects_a_write_that_does_not_match() {
    let mut replay = ReplayTransport::parse(RECORDING).unwrap();
    match replay.write(&from_hex("10ff0002").unwrap()) {
        Err(TransportError::Io(e)) => {
            assert!(e.contains("10ff0001") && e.contains("10ff0002"), "{e}");
        }
        other => panic!("expected a mismatch, got {other:?}"),
    }
    // The recorded report is still the one expected.
    replay.write(&from_hex("10ff0001").unwrap()).unwrap();
}

#[test]
fn replay_tells_feature_reports_from_output_reports() {
    let recording = r#"{"t_ms": 0, "dir": "feature", "data": "0090"}
{"t_ms": 1, "dir": "in", "data": "0122"}
{"t_ms": 2, "dir": "out", "data": "0091"}"#;
    let mut replay = ReplayTransport::parse(recording).unwrap();
    let err = replay.write(&[0x00, 0x90]).unwrap_err();
    assert!(
        matches!(&err, TransportError::Io(e) if e.contains("feature report 0090")),
        "{err:?}"
    );
    replay.write_feature(&[0x00, 0x90]).unwrap();
    assert_eq!(replay.read(soon()).unwrap(), [0x01, 0x22]);
    let err = replay.write_feature(&[0x00, 0x91]).unwrap_err();
    assert!(
        matches!(&err, TransportError::Io(e) if e.contains("output report 0091")),
        "{err:?}"
    );
    replay.write(&[0x00, 0x91]).unwrap();
    replay.finish().unwrap();
}

#[test]
fn replay_finish_names_an_unsent_feature_report() {
    let replay =
        ReplayTransport::parse(r#"{"t_ms": 0, "dir": "feature", "data": "0090"}"#).unwrap();
    let err = replay.finish().unwrap_err();
    assert!(err.contains("0090"), "{err}");
}

#[test]
fn replay_rejects_a_write_past_the_end() {
    let mut replay = ReplayTransport::parse(
        r#"{"t_ms":0,"dir":"in","data":"20"}
"#,
    )
    .unwrap();
    assert!(matches!(replay.write(&[0x10]), Err(TransportError::Io(_))));
    assert_eq!(
        replay.read(soon()).unwrap(),
        [0x20],
        "input before the write arrived"
    );
}

#[test]
fn replay_refuses_a_malformed_recording() {
    for bad in [
        "not json\n",
        r#"{"t_ms":0,"dir":"sideways","data":"10"}"#,
        r#"{"t_ms":0,"dir":"out","data":"1"}"#,
    ] {
        assert!(ReplayTransport::parse(bad).is_err(), "{bad}");
    }
}

// The recorder

#[derive(Clone, Default)]
struct SharedBuf(Arc<Mutex<Vec<u8>>>);

impl Write for SharedBuf {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl SharedBuf {
    fn lines(&self) -> Vec<Value> {
        String::from_utf8(self.0.lock().unwrap().clone())
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}

#[test]
fn a_recording_starts_with_a_header_that_warns_about_serial_numbers() {
    let buf = SharedBuf::default();
    let recorder = Recorder::new(Box::new(buf.clone()), &iface()).unwrap();
    recorder.record(Direction::Out, &[0x10, 0xff]);
    recorder.clone().record(Direction::In, &[0x11]);
    let lines = buf.lines();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0]["famulus_recording"], json!(1));
    assert_eq!(lines[0]["interface"]["id"], json!("1038:1858:3"));
    assert_eq!(lines[0]["warning"], json!(RECORDING_WARNING));
    assert!(RECORDING_WARNING.contains("serial numbers"));
    assert_eq!(lines[1]["dir"], json!("out"));
    assert_eq!(lines[1]["data"], json!("10ff"));
    assert_eq!(lines[2]["dir"], json!("in"));
    assert!(lines[2]["t_ms"].as_u64().unwrap() >= lines[1]["t_ms"].as_u64().unwrap());
}

#[test]
fn recording_file_names_suit_every_os() {
    assert_eq!(recording_file_name("1038:1858:3"), "1038-1858-3.jsonl");
    assert_eq!(
        recording_file_name("046d:c54d:2:0a1b2c3d"),
        "046d-c54d-2-0a1b2c3d.jsonl"
    );
}

#[test]
fn a_recording_written_to_disk_replays() {
    let dir = std::env::temp_dir().join(format!("famulus-record-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let recorder = Recorder::create(&dir, &iface()).unwrap();
    recorder.record(Direction::Out, &[0x10, 0x01]);
    recorder.record(Direction::In, &[0x11, 0x01]);
    recorder.record(Direction::In, &[0x20]);
    recorder.record(Direction::Out, &[0x10, 0x02]);
    drop(recorder);

    let path = dir.join("1038-1858-3.jsonl");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();

    let mut replay = ReplayTransport::parse(&text).unwrap();
    let mut unmatched = VecDeque::new();
    let reply = exchange(
        &mut replay,
        &[0x10, 0x01],
        Duration::from_millis(10),
        &|r| r[0] == 0x11,
        &mut unmatched,
    )
    .unwrap();
    assert_eq!(reply, [0x11, 0x01]);
    replay.write(&[0x10, 0x02]).unwrap();
    assert_eq!(replay.read(soon()).unwrap(), [0x20]);
    replay.finish().unwrap();
}

// The worker's port

type Written = Arc<Mutex<Vec<Vec<u8>>>>;

fn port() -> (
    Port<&'static str>,
    mpsc::Sender<Inbound<&'static str>>,
    Written,
) {
    let (tx, rx) = mpsc::channel();
    let written: Written = Arc::default();
    let sink = written.clone();
    let writer = Box::new(move |kind: ReportType, report: &[u8]| {
        assert_eq!(kind, ReportType::Output, "these tests write output reports");
        sink.lock().unwrap().push(report.to_vec());
        Ok(())
    });
    (Port::new(rx, Some(writer), None), tx, written)
}

#[test]
fn a_port_sets_requests_aside_while_a_session_waits_for_a_report() {
    let (mut port, tx, written) = port();
    port.write(&[0x10]).unwrap();
    assert_eq!(*written.lock().unwrap(), [vec![0x10]]);
    tx.send(Inbound::Request("snapshot")).unwrap();
    tx.send(Inbound::Report(vec![0x11])).unwrap();
    tx.send(Inbound::Request("write")).unwrap();
    assert_eq!(port.read(soon()).unwrap(), [0x11], "the request is skipped");
    assert_eq!(port.read(soon()), Err(TransportError::Timeout));
    // Once the session is done, the requests come back in order.
    assert_eq!(port.next(None), Next::Request("snapshot"));
    assert_eq!(port.next(None), Next::Request("write"));
    assert_eq!(port.next(Some(soon())), Next::Timeout);
}

#[test]
fn a_port_reports_reports_and_requests_in_arrival_order() {
    let (mut port, tx, _) = port();
    tx.send(Inbound::Report(vec![0x20])).unwrap();
    tx.send(Inbound::Request("probe")).unwrap();
    assert_eq!(port.next(None), Next::Report(vec![0x20]));
    assert_eq!(port.next(None), Next::Request("probe"));
}

#[test]
fn a_port_whose_senders_are_gone_is_closed() {
    let (mut port, tx, _) = port();
    drop(tx);
    assert_eq!(port.read(soon()), Err(TransportError::Gone));
    assert_eq!(port.next(None), Next::Closed);
}

#[test]
fn a_port_without_a_writer_has_nothing_to_write_to() {
    let (_tx, rx) = mpsc::channel::<Inbound<()>>();
    let mut port = Port::new(rx, None, None);
    assert_eq!(port.write(&[0x10]), Err(TransportError::Gone));
}

#[test]
fn a_port_records_what_it_writes() {
    let (tx, rx) = mpsc::channel::<Inbound<()>>();
    let buf = SharedBuf::default();
    let recorder = Recorder::new(Box::new(buf.clone()), &iface()).unwrap();
    let mut port = Port::new(
        rx,
        Some(Box::new(|_: ReportType, _: &[u8]| Ok(()))),
        Some(recorder),
    );
    port.write(&[0x10, 0x01]).unwrap();
    drop(tx);
    let lines = buf.lines();
    assert_eq!(lines[1]["dir"], json!("out"));
    assert_eq!(lines[1]["data"], json!("1001"));
}

#[test]
fn a_port_writes_and_records_feature_reports_as_such() {
    let (tx, rx) = mpsc::channel::<Inbound<()>>();
    let buf = SharedBuf::default();
    let recorder = Recorder::new(Box::new(buf.clone()), &iface()).unwrap();
    let kinds: Arc<Mutex<Vec<ReportType>>> = Arc::default();
    let sink = kinds.clone();
    let writer = Box::new(move |kind: ReportType, _: &[u8]| {
        sink.lock().unwrap().push(kind);
        Ok(())
    });
    let mut port = Port::new(rx, Some(writer), Some(recorder));
    port.write_feature(&[0x00, 0x90]).unwrap();
    port.write(&[0x00, 0x91]).unwrap();
    drop(tx);
    assert_eq!(
        *kinds.lock().unwrap(),
        [ReportType::Feature, ReportType::Output]
    );
    let lines = buf.lines();
    assert_eq!(lines[1]["dir"], json!("feature"));
    assert_eq!(lines[1]["data"], json!("0090"));
    assert_eq!(lines[2]["dir"], json!("out"));

    let text: Vec<String> = lines.iter().map(Value::to_string).collect();
    let mut replay = ReplayTransport::parse(&text.join("\n")).unwrap();
    replay.write_feature(&[0x00, 0x90]).unwrap();
    replay.write(&[0x00, 0x91]).unwrap();
    replay.finish().unwrap();
}

#[test]
fn a_port_without_a_writer_has_no_feature_reports_either() {
    let (_tx, rx) = mpsc::channel::<Inbound<()>>();
    let mut port = Port::new(rx, None, None);
    assert_eq!(port.write_feature(&[0x00]), Err(TransportError::Gone));
}
