// SPDX-License-Identifier: GPL-3.0-or-later
//! Recordings of real traffic (`famulusd --record`), for replay tests.
//!
//! One JSON object per line: a header naming the interface, then
//! `{"t_ms": 12, "dir": "out", "data": "10ff0001"}` per report.

use crate::transport::to_hex;
use famulus_model::HidInterface;
use serde::{Deserialize, Serialize};
use serde_json::json;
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
    /// A feature report from the host to the device.
    Feature,
}

/// `<interface id>.jsonl`, with each `:` written as `-`, which Windows allows.
pub fn recording_file_name(interface_id: &str) -> String {
    format!("{}.jsonl", interface_id.replace(':', "-"))
}

/// One recorded report.
#[derive(Serialize, Deserialize)]
pub(crate) struct Entry {
    pub t_ms: u64,
    pub dir: Direction,
    pub data: String,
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
        let file = std::fs::File::create(dir.join(recording_file_name(&interface.id)))?;
        Recorder::new(Box::new(file), interface)
    }

    /// Writes the header to `out`.
    pub fn new(mut out: Box<dyn Write + Send>, interface: &HidInterface) -> io::Result<Recorder> {
        let header = json!({
            "famulus_recording": 1,
            "interface": interface,
            "warning": RECORDING_WARNING,
        });
        writeln!(out, "{header}")?;
        out.flush()?;
        Ok(Recorder {
            inner: Arc::new(Mutex::new(Inner {
                out,
                start: Instant::now(),
                failed: false,
            })),
        })
    }

    /// Records one report. A failed write is reported once and recording stops.
    pub fn record(&self, dir: Direction, data: &[u8]) {
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        if inner.failed {
            return;
        }
        let entry = Entry {
            t_ms: u64::try_from(inner.start.elapsed().as_millis()).unwrap_or(u64::MAX),
            dir,
            data: to_hex(data),
        };
        let line = serde_json::to_string(&entry).unwrap_or_default();
        if let Err(e) = writeln!(inner.out, "{line}").and_then(|()| inner.out.flush()) {
            eprintln!("famulusd: recording stopped: {e}");
            inner.failed = true;
        }
    }
}
