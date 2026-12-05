// SPDX-License-Identifier: GPL-3.0-or-later
//! Where interfaces come from: hidapi, or `--demo`'s pseudo-interfaces.

use crate::core::{Backend, CoreEvent};
use crate::worker::Inbox;
use famulus_drivers::Driver;
use famulus_hid::{Enumerator, Found};
use std::path::PathBuf;
use std::sync::mpsc::Sender;

/// Real HID interfaces through hidapi, created lazily so a failure to
/// initialise is retried on the next scan.
#[derive(Default)]
pub struct HidBackend {
    hid: Option<Enumerator>,
    /// `--record`: where each claimed interface's traffic is recorded.
    pub record: Option<PathBuf>,
}

impl Backend for HidBackend {
    fn scan(&mut self) -> Result<Vec<Found>, String> {
        let hid = match &mut self.hid {
            Some(hid) => hid,
            empty => empty.insert(Enumerator::new().map_err(|e| e.to_string())?),
        };
        hid.scan().map_err(|e| e.to_string())
    }

    fn start(
        &mut self,
        found: &Found,
        driver: &'static dyn Driver,
        core: Sender<CoreEvent>,
    ) -> Result<Inbox, String> {
        let _ = (found, driver, core);
        todo!("HidBackend::start")
    }
}

/// `--demo`: the demo driver's pseudo-interfaces, and no HID at all.
pub struct DemoBackend;

impl Backend for DemoBackend {
    fn scan(&mut self) -> Result<Vec<Found>, String> {
        todo!("DemoBackend::scan")
    }

    fn start(
        &mut self,
        found: &Found,
        driver: &'static dyn Driver,
        core: Sender<CoreEvent>,
    ) -> Result<Inbox, String> {
        let _ = (found, driver, core);
        todo!("DemoBackend::start")
    }
}
