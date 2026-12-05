// SPDX-License-Identifier: GPL-3.0-or-later
//! Where interfaces come from: hidapi, or `--demo`'s pseudo-interfaces.

use crate::core::Backend;
use crate::worker::{self, CoreLink, Inbox};
use famulus_drivers::{Session, demo};
use famulus_hid::{Enumerator, Found, Port, Recorder, forward_reports, hidapi_writer};
use std::path::PathBuf;
use std::sync::mpsc;

/// Real HID interfaces through hidapi, created lazily so a failure to
/// initialise is retried on the next scan.
pub struct HidBackend {
    hid: Option<Enumerator>,
    /// `--record`: where each claimed interface's traffic is recorded.
    record: Option<PathBuf>,
}

impl HidBackend {
    pub fn new(record: Option<PathBuf>) -> Self {
        Self { hid: None, record }
    }
}

impl Backend for HidBackend {
    fn scan(&mut self) -> Result<Vec<Found>, String> {
        let hid = match &mut self.hid {
            Some(hid) => hid,
            empty => empty.insert(Enumerator::new().map_err(|e| e.to_string())?),
        };
        hid.scan().map_err(|e| e.to_string())
    }

    /// Opens the interface twice: the worker writes on one handle while a
    /// reader thread blocks reading the other.
    fn start(
        &mut self,
        found: &Found,
        session: Box<dyn Session>,
        link: CoreLink,
    ) -> Result<Inbox, String> {
        let hid = self.hid.as_ref().ok_or("hidapi isn't initialised")?;
        let writer = hid.open(&found.path).map_err(|e| e.to_string())?;
        let reader = hid.open(&found.path).map_err(|e| e.to_string())?;
        let recorder = match &self.record {
            Some(dir) => Some(
                Recorder::create(dir, &found.info)
                    .map_err(|e| format!("can't record to {}: {e}", dir.display()))?,
            ),
            None => None,
        };
        let (tx, rx) = mpsc::channel();
        let reports = tx.clone();
        let recording = recorder.clone();
        std::thread::Builder::new()
            .name(format!("read {}", found.info.id))
            .spawn(move || {
                crate::priority::for_this_thread();
                forward_reports(reader, reports, recording);
            })
            .map_err(|e| e.to_string())?;
        let port = Port::new(rx, Some(hidapi_writer(writer)), recorder);
        worker::spawn(port, session, link).map_err(|e| e.to_string())?;
        Ok(tx)
    }
}

/// `--demo`: the demo driver's pseudo-interfaces, and no HID at all.
pub struct DemoBackend;

impl Backend for DemoBackend {
    fn scan(&mut self) -> Result<Vec<Found>, String> {
        Ok(demo::interfaces()
            .into_iter()
            .map(|info| Found {
                info,
                path: String::new(),
            })
            .collect())
    }

    fn start(
        &mut self,
        _found: &Found,
        session: Box<dyn Session>,
        link: CoreLink,
    ) -> Result<Inbox, String> {
        let (tx, rx) = mpsc::channel();
        worker::spawn(Port::new(rx, None, None), session, link).map_err(|e| e.to_string())?;
        Ok(tx)
    }
}
