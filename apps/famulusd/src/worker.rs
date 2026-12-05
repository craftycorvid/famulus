// SPDX-License-Identifier: GPL-3.0-or-later
//! A claimed interface's worker thread: it runs the interface's session and
//! the device manager's [`Runtime`] beside it, and sleeps on its channel:
//! `recv()` with no timer pending, `recv_timeout` until the next one.

use crate::core::CoreEvent;
use crate::runtime::{Assigned, Link, Op, Report, Runtime};
use famulus_drivers::{DeviceDesc, Session};
use famulus_hid::{Inbound, Next, Port};
use std::io;
use std::sync::mpsc::{self, Sender};

/// What the core sends a worker.
#[derive(Debug, Clone, PartialEq)]
pub enum WorkerMsg {
    Request {
        request: u64,
        device: String,
        op: Op,
    },
    /// The interface is gone.
    Stop,
}

/// A worker's channel: input reports from its reader, requests from the core.
pub type Inbox = Sender<Inbound<WorkerMsg>>;

/// The worker's way to the core.
pub struct CoreLink {
    pub interface: String,
    pub driver: &'static str,
    pub core: Sender<CoreEvent>,
}

impl Link for CoreLink {
    fn appeared(&mut self, desc: &DeviceDesc) -> Assigned {
        let _ = (desc, mpsc::channel::<()>);
        todo!("CoreLink::appeared")
    }

    fn send(&mut self, report: Report) {
        let _ = report;
        todo!("CoreLink::send")
    }
}

/// Runs a session until the core says stop or every sender is gone, then
/// reports its devices gone.
pub fn run(mut port: Port<WorkerMsg>, session: Box<dyn Session>, mut link: CoreLink) {
    let _ = (
        &mut port,
        session,
        &mut link,
        Next::<WorkerMsg>::Closed,
        Runtime::new,
    );
    todo!("worker::run")
}

/// Starts a worker thread for `interface`.
pub fn spawn(port: Port<WorkerMsg>, session: Box<dyn Session>, link: CoreLink) -> io::Result<()> {
    let _ = (port, session, link);
    todo!("worker::spawn")
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
