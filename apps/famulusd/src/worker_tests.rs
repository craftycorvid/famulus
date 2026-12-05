// SPDX-License-Identifier: GPL-3.0-or-later
//! A worker thread with a scripted session: the test plays the core.

use super::*;
use crate::core::CoreEvent;
use famulus_drivers::{Cx, DeviceDesc, DriverError, SessionEvent};
use famulus_ipc::Event;
use famulus_model::{
    Battery, BatteryState, DeviceInfo, DeviceKind, Group, Kind, SettingSpec, SupportLevel,
};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(5);
const ID: &str = "w:k";

/// One device. Reading "wait" waits for an input report and returns it as
/// text; it asks for a timer `timer_in` after starting, and reports a
/// battery level when it fires. Stopping takes a while, then says so.
struct Waiter {
    timer: Option<Instant>,
    stopped: Arc<AtomicBool>,
}

impl Session for Waiter {
    fn start(&mut self, cx: &mut Cx) {
        cx.emit(SessionEvent::Appeared(DeviceDesc {
            key: "k".into(),
            name: "Waiter".into(),
            kind: DeviceKind::Other,
            support: SupportLevel::Untested,
            via: None,
            connection: None,
            details: Vec::new(),
            settings: vec![
                SettingSpec::new("wait", "Wait", Kind::Text, Group::Other),
                SettingSpec::new("note", "Note", Kind::Text, Group::Other).write_only(),
            ],
        }));
        cx.emit(SessionEvent::Online {
            key: "k".into(),
            values: Map::new(),
        });
    }

    fn read(&mut self, cx: &mut Cx, _key: &str, _setting: &str) -> Result<Value, DriverError> {
        let report = cx.io.read(Instant::now() + PATIENCE)?;
        Ok(json!(String::from_utf8_lossy(&report)))
    }

    fn write(
        &mut self,
        _cx: &mut Cx,
        _key: &str,
        _setting: &str,
        value: &Value,
    ) -> Result<Value, DriverError> {
        Ok(value.clone())
    }

    fn probe(&mut self, _cx: &mut Cx, _key: &str) -> Value {
        json!("probed")
    }

    fn next_timer(&self) -> Option<Instant> {
        self.timer
    }

    fn stop(&mut self, _cx: &mut Cx) {
        thread::sleep(Duration::from_millis(50));
        self.stopped.store(true, Ordering::SeqCst);
    }

    fn timer(&mut self, cx: &mut Cx) {
        self.timer = None;
        cx.emit(SessionEvent::Battery {
            key: "k".into(),
            battery: Some(Battery {
                level: Some(42),
                state: BatteryState::Discharging,
                voltage_mv: None,
            }),
        });
    }
}

struct Rig {
    to_worker: Inbox,
    from_worker: Receiver<CoreEvent>,
    thread: JoinHandle<()>,
    stopped: Arc<AtomicBool>,
}

fn start(timer: Option<Instant>) -> Rig {
    let (to_worker, inbox) = mpsc::channel();
    let (core, from_worker) = mpsc::channel();
    let link = CoreLink {
        worker: 7,
        interface: "iface".into(),
        driver: "w",
        core,
    };
    let port = Port::new(inbox, None, None);
    let stopped = Arc::new(AtomicBool::new(false));
    let session = Waiter {
        timer,
        stopped: stopped.clone(),
    };
    let thread = thread::spawn(move || run(port, Box::new(session), link));
    let mut rig = Rig {
        to_worker,
        from_worker,
        thread,
        stopped,
    };
    // Play the core's part of the handshake.
    match rig.next() {
        CoreEvent::Appeared {
            worker,
            driver,
            desc,
            reply,
        } => {
            assert_eq!((worker, driver, desc.key.as_str()), (7, "w", "k"));
            reply
                .send(Assigned {
                    info: DeviceInfo {
                        id: ID.into(),
                        name: desc.name,
                        kind: desc.kind,
                        driver: "w".into(),
                        support: desc.support,
                        via: None,
                    },
                    stored: Map::new(),
                })
                .unwrap();
        }
        _ => panic!("expected Appeared first"),
    }
    assert_eq!(
        rig.report(),
        Report::Event(Event::DeviceOnline {
            device: ID.into(),
            online: true
        })
    );
    rig
}

impl Rig {
    fn next(&mut self) -> CoreEvent {
        self.from_worker
            .recv_timeout(PATIENCE)
            .expect("the worker reports")
    }

    fn report(&mut self) -> Report {
        match self.next() {
            CoreEvent::Worker { worker, report } => {
                assert_eq!(worker, 7, "reports name their worker");
                report
            }
            _ => panic!("expected a worker report"),
        }
    }

    fn ask(&self, request: u64, op: Op) {
        self.to_worker
            .send(Inbound::Request(WorkerMsg::Request {
                request,
                device: ID.into(),
                op,
            }))
            .unwrap();
    }
}

fn reply(request: u64, value: Value) -> Report {
    Report::Reply {
        request,
        result: Ok(value),
    }
}

#[test]
fn a_worker_starts_its_session_and_answers_requests() {
    let mut rig = start(None);
    rig.ask(1, Op::Probe);
    assert_eq!(rig.report(), reply(1, json!("probed")));
}

#[test]
fn requests_wait_while_the_session_waits_for_a_report() {
    let mut rig = start(None);
    rig.ask(
        1,
        Op::Read {
            setting: "wait".into(),
        },
    );
    rig.ask(2, Op::Probe);
    rig.to_worker
        .send(Inbound::Report(b"hello".to_vec()))
        .unwrap();
    assert_eq!(
        rig.report(),
        Report::Event(Event::SettingChanged {
            device: ID.into(),
            setting: "wait".into(),
            value: json!("hello"),
        })
    );
    assert_eq!(rig.report(), reply(1, json!("hello")));
    assert_eq!(
        rig.report(),
        reply(2, json!("probed")),
        "then the one set aside"
    );
}

#[test]
fn timers_fire_when_due() {
    let mut rig = start(Some(Instant::now() + Duration::from_millis(50)));
    assert_eq!(
        rig.report(),
        Report::Event(Event::BatteryChanged {
            device: ID.into(),
            battery: Some(Battery {
                level: Some(42),
                state: BatteryState::Discharging,
                voltage_mv: None,
            })
        })
    );
}

#[test]
fn stop_reports_every_device_gone_and_ends_the_thread() {
    let mut rig = start(None);
    rig.to_worker
        .send(Inbound::Request(WorkerMsg::Stop { done: None }))
        .unwrap();
    assert_eq!(
        rig.report(),
        Report::Event(Event::DeviceRemoved { device: ID.into() })
    );
    rig.thread.join().unwrap();
}

#[test]
fn losing_every_sender_stops_it_too() {
    let Rig {
        to_worker,
        from_worker,
        thread,
        ..
    } = start(None);
    drop(to_worker);
    match from_worker.recv_timeout(PATIENCE).unwrap() {
        CoreEvent::Worker { report, .. } => assert_eq!(
            report,
            Report::Event(Event::DeviceRemoved { device: ID.into() })
        ),
        _ => panic!("expected the device to be reported gone"),
    }
    thread.join().unwrap();
}

#[test]
fn a_stop_holds_done_until_the_session_has_stopped() {
    let rig = start(None);
    let (done, finished) = mpsc::channel::<()>();
    rig.to_worker
        .send(Inbound::Request(WorkerMsg::Stop { done: Some(done) }))
        .unwrap();
    assert_eq!(
        finished.recv_timeout(PATIENCE),
        Err(mpsc::RecvTimeoutError::Disconnected),
        "done is dropped, never sent"
    );
    assert!(
        rig.stopped.load(Ordering::SeqCst),
        "and only after the session stopped"
    );
    rig.thread.join().unwrap();
}

#[test]
fn a_value_stored_elsewhere_reaches_the_runtime() {
    let mut rig = start(None);
    rig.to_worker
        .send(Inbound::Request(WorkerMsg::Stored {
            device: ID.into(),
            setting: "note".into(),
            value: json!("from the other connection"),
        }))
        .unwrap();
    rig.ask(1, Op::Snapshot);
    match rig.report() {
        Report::Reply {
            request: 1,
            result: Ok(snapshot),
        } => assert_eq!(
            snapshot["values"]["note"],
            json!("from the other connection")
        ),
        other => panic!("expected the snapshot, got {other:?}"),
    }
}
