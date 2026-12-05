// SPDX-License-Identifier: GPL-3.0-or-later
//! The hidapi transport: a worker's side of a claimed interface.
//!
//! The interface is opened twice. A reader thread blocks in `read()` on one
//! handle and forwards every input report to the worker's channel
//! ([`forward_reports`]); the worker writes on the other handle. (`HidDevice`
//! is `Send` but not `Sync`, so one handle can't serve both threads.) The
//! worker's channel also carries the core's requests: a request that arrives
//! while a session waits for a report is set aside until the session is done.

use crate::record::{Direction, Recorder};
use crate::transport::{Transport, TransportError};
use hidapi::HidDevice;
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

/// What arrives on a worker's channel.
pub enum Inbound<R> {
    /// An input report, from the reader thread.
    Report(Vec<u8>),
    /// A request, from the core.
    Request(R),
}

/// What the worker should do next.
#[derive(Debug, PartialEq, Eq)]
pub enum Next<R> {
    Report(Vec<u8>),
    Request(R),
    /// The deadline passed.
    Timeout,
    /// Every sender is gone.
    Closed,
}

/// Sends one output report to the device.
pub type Writer = Box<dyn FnMut(&[u8]) -> Result<(), TransportError> + Send>;

pub struct Port<R> {
    inbox: Receiver<Inbound<R>>,
    deferred: VecDeque<R>,
    writer: Option<Writer>,
    recorder: Option<Recorder>,
}

impl<R> Port<R> {
    /// `writer` is `None` for an interface with nothing to write to (`demo`).
    pub fn new(
        inbox: Receiver<Inbound<R>>,
        writer: Option<Writer>,
        recorder: Option<Recorder>,
    ) -> Self {
        Self {
            inbox,
            deferred: VecDeque::new(),
            writer,
            recorder,
        }
    }

    /// A set-aside request first; otherwise whatever arrives before
    /// `deadline`, or before anything arrives at all when there's none.
    pub fn next(&mut self, deadline: Option<Instant>) -> Next<R> {
        let _ = (deadline, &self.inbox, &self.deferred);
        todo!("Port::next")
    }
}

impl<R> Transport for Port<R> {
    fn write(&mut self, report: &[u8]) -> Result<(), TransportError> {
        let _ = (report, &self.writer, &self.recorder);
        todo!("Port::write")
    }

    fn read(&mut self, deadline: Instant) -> Result<Vec<u8>, TransportError> {
        let _ = deadline;
        todo!("Port::read")
    }
}

/// Writes through a hidapi handle.
pub fn hidapi_writer(device: HidDevice) -> Writer {
    Box::new(move |report| {
        device
            .write(report)
            .map(drop)
            .map_err(|e| TransportError::Io(e.to_string()))
    })
}

/// The reader thread's loop: blocks in `read()` and forwards every input
/// report until the interface goes away or the worker stops listening.
pub fn forward_reports<R>(device: HidDevice, to: Sender<Inbound<R>>, recorder: Option<Recorder>) {
    let mut buf = [0u8; 1024];
    loop {
        match device.read(&mut buf) {
            Ok(0) => continue,
            Ok(n) => {
                if let Some(recorder) = &recorder {
                    recorder.record(Direction::In, &buf[..n]);
                }
                if to.send(Inbound::Report(buf[..n].to_vec())).is_err() {
                    return;
                }
            }
            Err(_) => return,
        }
    }
}
