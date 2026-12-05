// SPDX-License-Identifier: GPL-3.0-or-later
//! Transports for tests: a scripted fake, and replays of real recordings.

use crate::record::{Direction, Entry};
use crate::transport::{ReportType, Transport, TransportError, from_hex, to_hex};
use std::collections::VecDeque;
use std::time::Instant;

enum Step {
    Expect {
        kind: ReportType,
        out: Vec<u8>,
        replies: Vec<Vec<u8>>,
    },
    Input(Vec<u8>),
}

fn kind_name(kind: ReportType) -> &'static str {
    match kind {
        ReportType::Output => "output",
        ReportType::Feature => "feature",
    }
}

fn with_article(kind: ReportType) -> &'static str {
    match kind {
        ReportType::Output => "an output",
        ReportType::Feature => "a feature",
    }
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
    pub fn expect(self, out: &[u8], replies: &[&[u8]]) -> Self {
        self.expect_kind(ReportType::Output, out, replies)
    }

    /// Expects the feature report `out` next, and answers it with `replies`.
    pub fn expect_feature(self, out: &[u8], replies: &[&[u8]]) -> Self {
        self.expect_kind(ReportType::Feature, out, replies)
    }

    fn expect_kind(mut self, kind: ReportType, out: &[u8], replies: &[&[u8]]) -> Self {
        self.steps.push_back(Step::Expect {
            kind,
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
        let left: Vec<String> = self
            .steps
            .iter()
            .map(|step| match step {
                Step::Expect {
                    kind: ReportType::Output,
                    out,
                    ..
                } => format!("expect {}", to_hex(out)),
                Step::Expect { out, .. } => format!("expect feature {}", to_hex(out)),
                Step::Input(report) => format!("input {}", to_hex(report)),
            })
            .chain(self.inbox.iter().map(|r| format!("unread {}", to_hex(r))))
            .collect();
        assert!(
            left.is_empty(),
            "the script isn't finished: {}",
            left.join(", ")
        );
    }

    /// Input steps at the front have "arrived".
    fn deliver_input(&mut self) {
        while let Some(Step::Input(_)) = self.steps.front() {
            if let Some(Step::Input(report)) = self.steps.pop_front() {
                self.inbox.push_back(report);
            }
        }
    }
}

impl FakeTransport {
    fn sent(&mut self, kind: ReportType, report: &[u8]) -> Result<(), TransportError> {
        self.deliver_input();
        match self.steps.pop_front() {
            Some(Step::Expect {
                kind: expected,
                out,
                replies,
            }) if expected == kind && out == report => {
                self.inbox.extend(replies);
                Ok(())
            }
            Some(Step::Expect {
                kind: expected,
                out,
                ..
            }) if expected == kind => {
                let word = if kind == ReportType::Feature {
                    "feature "
                } else {
                    ""
                };
                panic!(
                    "unexpected {word}report {}, expected {}",
                    to_hex(report),
                    to_hex(&out)
                )
            }
            Some(Step::Expect {
                kind: expected,
                out,
                ..
            }) => panic!(
                "unexpected {} report {}, expected {} report {}",
                kind_name(kind),
                to_hex(report),
                with_article(expected),
                to_hex(&out)
            ),
            _ => panic!("unexpected report {}: the script has ended", to_hex(report)),
        }
    }
}

impl Transport for FakeTransport {
    fn write(&mut self, report: &[u8]) -> Result<(), TransportError> {
        self.sent(ReportType::Output, report)
    }

    fn write_feature(&mut self, report: &[u8]) -> Result<(), TransportError> {
        self.sent(ReportType::Feature, report)
    }

    fn read(&mut self, _deadline: Instant) -> Result<Vec<u8>, TransportError> {
        if self.inbox.is_empty() {
            self.deliver_input();
        }
        self.inbox.pop_front().ok_or(TransportError::Timeout)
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
        let mut entries = VecDeque::new();
        for (n, line) in recording.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let value: serde_json::Value =
                serde_json::from_str(line).map_err(|e| format!("line {}: {e}", n + 1))?;
            if value.get("famulus_recording").is_some() {
                continue;
            }
            let entry: Entry =
                serde_json::from_value(value).map_err(|e| format!("line {}: {e}", n + 1))?;
            let data = from_hex(&entry.data).map_err(|e| format!("line {}: {e}", n + 1))?;
            entries.push_back((entry.dir, data));
        }
        Ok(Self {
            entries,
            inbox: VecDeque::new(),
        })
    }

    /// Err with what's left unless every recorded output report was sent.
    pub fn finish(&self) -> Result<(), String> {
        let left: Vec<String> = self
            .entries
            .iter()
            .filter(|(dir, _)| *dir != Direction::In)
            .map(|(_, data)| to_hex(data))
            .collect();
        if left.is_empty() {
            Ok(())
        } else {
            Err(format!("recorded reports never sent: {}", left.join(", ")))
        }
    }

    /// Recorded input before the next output report has "arrived".
    fn deliver_input(&mut self) {
        while let Some((Direction::In, _)) = self.entries.front() {
            if let Some((_, data)) = self.entries.pop_front() {
                self.inbox.push_back(data);
            }
        }
    }
}

impl ReplayTransport {
    fn sent(&mut self, dir: Direction, report: &[u8]) -> Result<(), TransportError> {
        self.deliver_input();
        let name = |dir: &Direction| match dir {
            Direction::Feature => "feature report",
            _ => "output report",
        };
        match self.entries.front() {
            Some((recorded_dir, recorded)) if *recorded_dir == dir && recorded == report => {
                self.entries.pop_front();
                Ok(())
            }
            Some((recorded_dir, recorded)) => Err(TransportError::Io(format!(
                "replay: the recording has {} {} next, not {} {}",
                name(recorded_dir),
                to_hex(recorded),
                name(&dir),
                to_hex(report)
            ))),
            None => Err(TransportError::Io(format!(
                "replay: the recording has ended, but {} {} was sent",
                name(&dir),
                to_hex(report)
            ))),
        }
    }
}

impl Transport for ReplayTransport {
    fn write(&mut self, report: &[u8]) -> Result<(), TransportError> {
        self.sent(Direction::Out, report)
    }

    fn write_feature(&mut self, report: &[u8]) -> Result<(), TransportError> {
        self.sent(Direction::Feature, report)
    }

    fn read(&mut self, _deadline: Instant) -> Result<Vec<u8>, TransportError> {
        if self.inbox.is_empty() {
            self.deliver_input();
        }
        self.inbox.pop_front().ok_or(TransportError::Timeout)
    }
}
