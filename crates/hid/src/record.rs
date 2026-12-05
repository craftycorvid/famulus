// SPDX-License-Identifier: GPL-3.0-or-later
//! Recordings of real traffic (`famulusd --record`), for replay tests.
//!
//! One JSON object per line: a header naming the interface, then
//! `{"t_ms": 12, "dir": "out", "data": "10ff0001"}` per report.

use famulus_model::HidInterface;
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Said in every recording's header and in `famulusd --help`.
pub const RECORDING_WARNING: &str = "Recordings can contain serial numbers and other details \
     that identify your devices. Read one before sharing it.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// From the host to the device.
    Out,
    /// From the device to the host.
    In,
}

/// `<interface id>.jsonl`, with each `:` written as `-`, which Windows allows.
pub fn recording_file_name(interface_id: &str) -> String {
    let _ = interface_id;
    todo!("recording_file_name")
}

struct Inner {
    out: Box<dyn Write + Send>,
    start: Instant,
    failed: bool,
}

/// Writes one interface's recording. Clones share the file, so the reader
/// thread and the worker can both record.
#[derive(Clone)]
pub struct Recorder {
    inner: Arc<Mutex<Inner>>,
}

impl Recorder {
    /// Creates `<dir>/<file name>` and writes the header.
    pub fn create(dir: &Path, interface: &HidInterface) -> io::Result<Recorder> {
        let _ = (dir, interface);
        todo!("Recorder::create")
    }

    /// Writes the header to `out`.
    pub fn new(out: Box<dyn Write + Send>, interface: &HidInterface) -> io::Result<Recorder> {
        let _ = (out, interface);
        todo!("Recorder::new")
    }

    /// Records one report. A failed write is reported once and recording stops.
    pub fn record(&self, dir: Direction, data: &[u8]) {
        let _ = (dir, data, &self.inner);
        todo!("Recorder::record")
    }
}

impl Inner {
    #[allow(dead_code)]
    fn touch(&mut self) -> (&mut Box<dyn Write + Send>, Instant, bool) {
        (&mut self.out, self.start, self.failed)
    }
}
