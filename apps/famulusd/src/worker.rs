// SPDX-License-Identifier: GPL-3.0-or-later
//! A claimed interface's worker thread: it runs the interface's session and
//! the device manager's [`Runtime`] beside it, and sleeps on its channel:
//! `recv()` with no timer pending, `recv_timeout` until the next one.

use crate::core::CoreEvent;
use crate::runtime::{Assigned, Link, Op, Report, Runtime};
use famulus_drivers::{DeviceDesc, Session};
use famulus_hid::{Inbound, Next, Port};
use famulus_model::DeviceInfo;
use serde_json::Value;
use std::io;
use std::sync::mpsc::{self, Sender};

/// What the core sends a worker.
#[derive(Debug, Clone)]
pub enum WorkerMsg {
    Request {
        request: u64,
        device: String,
        op: Op,
    },
    /// A value accepted through another of the device's connections.
    #[allow(dead_code)] // until the core merges connections (the next step)
    Stored {
        device: String,
        setting: String,
        value: Value,
    },
    /// The interface is gone, or the daemon is quitting. `done` is dropped
    /// once the session has stopped, for a core that waits for that.
    Stop { done: Option<Sender<()>> },
}

/// A worker's channel: input reports from its reader, requests from the core.
pub type Inbox = Sender<Inbound<WorkerMsg>>;

/// The worker's way to the core.
pub struct CoreLink {
    /// The core's serial number for this worker: a worker for an interface
    /// that came back is a different worker.
    pub worker: u64,
    pub interface: String,
    pub driver: &'static str,
    pub core: Sender<CoreEvent>,
}

impl Link for CoreLink {
    fn appeared(&mut self, desc: &DeviceDesc) -> Assigned {
        let (reply, answer) = mpsc::channel();
        let asked = self.core.send(CoreEvent::Appeared {
            worker: self.worker,
            driver: self.driver,
            desc: desc.clone(),
            reply,
        });
        match asked.ok().and_then(|()| answer.recv().ok()) {
            Some(assigned) => assigned,
            // The core is gone (the daemon is stopping) or has stopped this
            // worker: nobody will ask about the device.
            None => Assigned {
                info: DeviceInfo {
                    id: format!("{}:{}", self.driver, desc.key),
                    name: desc.name.clone(),
                    kind: desc.kind,
                    driver: self.driver.into(),
                    support: desc.support,
                    via: None,
                },
                stored: Default::default(),
            },
        }
    }

    fn send(&mut self, report: Report) {
        let _ = self.core.send(CoreEvent::Worker {
            worker: self.worker,
            report,
        });
    }
}

/// Runs a session until the core says stop or every sender is gone, then
/// reports its devices gone.
pub fn run(mut port: Port<WorkerMsg>, session: Box<dyn Session>, mut link: CoreLink) {
    let mut runtime = Runtime::new(session);
    runtime.start(&mut port, &mut link);
    // Held until the session has stopped, for a core that waits on it.
    let mut done = None;
    loop {
        match port.next(runtime.next_timer()) {
            Next::Request(WorkerMsg::Request {
                request,
                device,
                op,
            }) => runtime.request(&mut port, &mut link, request, &device, op),
            Next::Report(report) => runtime.report(&mut port, &mut link, &report),
            Next::Timeout => runtime.timer(&mut port, &mut link),
            Next::Request(WorkerMsg::Stored {
                device,
                setting,
                value,
            }) => runtime.stored(&device, &setting, value),
            Next::Request(WorkerMsg::Stop { done: d }) => {
                done = d;
                break;
            }
            Next::Closed => break,
        }
    }
    runtime.stop(&mut port, &mut link);
    drop(done);
}

/// Starts a worker thread for `interface`.
pub fn spawn(port: Port<WorkerMsg>, session: Box<dyn Session>, link: CoreLink) -> io::Result<()> {
    std::thread::Builder::new()
        .name(format!("worker {}", link.interface))
        .spawn(move || {
            crate::priority::for_this_thread();
            run(port, session, link);
        })
        .map(drop)
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
