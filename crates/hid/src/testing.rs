// SPDX-License-Identifier: GPL-3.0-or-later
//! Transports for tests: a scripted fake, and replays of real recordings.

use crate::record::Direction;
use crate::transport::{Transport, TransportError};
use std::collections::VecDeque;
use std::time::Instant;

enum Step {
    Expect { out: Vec<u8>, replies: Vec<Vec<u8>> },
    Input(Vec<u8>),
}

/// A scripted interface. Each step expects one output report and answers
/// with input reports, or delivers an input report unasked. An output report
/// the script doesn't expect panics, failing the test. Time doesn't pass: a
/// read with nothing to deliver times out at once.
#[derive(Default)]
pub struct FakeTransport {
    steps: VecDeque<Step>,
    inbox: VecDeque<Vec<u8>>,
}

impl FakeTransport {
    pub fn new() -> Self {
        Self::default()
    }

    /// Expects `out` next, and answers it with `replies`.
    pub fn expect(mut self, out: &[u8], replies: &[&[u8]]) -> Self {
        self.steps.push_back(Step::Expect {
            out: out.to_vec(),
            replies: replies.iter().map(|r| r.to_vec()).collect(),
        });
        self
    }

    /// Delivers `report` unasked, once the steps before it have run.
    pub fn input(mut self, report: &[u8]) -> Self {
        self.steps.push_back(Step::Input(report.to_vec()));
        self
    }

    /// Panics unless every step has run and every report has been read.
    #[track_caller]
    pub fn assert_done(&self) {
        todo!("FakeTransport::assert_done")
    }
}

impl Transport for FakeTransport {
    fn write(&mut self, report: &[u8]) -> Result<(), TransportError> {
        let _ = report;
        todo!("FakeTransport::write")
    }

    fn read(&mut self, _deadline: Instant) -> Result<Vec<u8>, TransportError> {
        todo!("FakeTransport::read")
    }
}

/// Plays back a recording made with `famulusd --record`: every output report
/// must match the next one recorded, and the recorded input reports are
/// delivered in order.
pub struct ReplayTransport {
    entries: VecDeque<(Direction, Vec<u8>)>,
    inbox: VecDeque<Vec<u8>>,
}

impl ReplayTransport {
    /// Reads a recording, one JSON object per line. The header line is skipped.
    pub fn parse(recording: &str) -> Result<Self, String> {
        let _ = recording;
        todo!("ReplayTransport::parse")
    }

    /// Err with what's left unless every recorded output report was sent.
    pub fn finish(&self) -> Result<(), String> {
        todo!("ReplayTransport::finish")
    }
}

impl Transport for ReplayTransport {
    fn write(&mut self, report: &[u8]) -> Result<(), TransportError> {
        let _ = (report, &self.entries, &self.inbox);
        todo!("ReplayTransport::write")
    }

    fn read(&mut self, _deadline: Instant) -> Result<Vec<u8>, TransportError> {
        todo!("ReplayTransport::read")
    }
}
