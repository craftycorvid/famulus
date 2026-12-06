// SPDX-License-Identifier: GPL-3.0-or-later
//! The Logitech driver: HID++ receivers, mice and headsets (M1 spec 3,
//! docs/specs/2026-12-06-m1-logitech.md), ported from Solaar 1.1.20.
//!
//! One session per claimed interface: a receiver and the devices paired with
//! it, or a device on its own USB interface. Claims come from the tables in
//! `famulus-devicedb`, never from the usage page alone, so the kernel's own
//! node for each paired device isn't claimed too.

pub mod channel;
pub mod discovery;
pub mod hidpp;
pub mod receiver;

use crate::clock::{Clock, SystemClock};
use crate::{Driver, Session};
use famulus_model::HidInterface;
use std::time::Duration;

/// How often a device on its own USB interface with a wireless link (a
/// headset's dongle) is checked.
pub const POLL: Duration = Duration::from_secs(60);

pub struct Logitech;

pub static LOGITECH: Logitech = Logitech;

impl Driver for Logitech {
    fn name(&self) -> &'static str {
        "logitech"
    }

    fn claims(&self, interface: &HidInterface) -> bool {
        let _ = interface;
        todo!("m1-logitech: the session")
    }

    fn start(&self, interface: &HidInterface) -> Box<dyn Session> {
        self.start_with(interface, Box::new(SystemClock))
    }
}

impl Logitech {
    /// A session that takes its time from `clock`.
    pub fn start_with(&self, interface: &HidInterface, clock: Box<dyn Clock>) -> Box<dyn Session> {
        let _ = (interface, clock);
        todo!("m1-logitech: the session")
    }
}
