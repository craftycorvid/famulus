// SPDX-License-Identifier: GPL-3.0-or-later
//! SteelSeries mice, driven from the definitions in `famulus-devicedb`.
//!
//! One session per claimed interface, holding one device: the model behind
//! that USB ID, over that connection. Every setting is write-only and kept in
//! the mouse's flash, which a save command writes 2 s after the last accepted
//! write (docs/specs/2026-12-05-m1-steelseries.md, "The engine").

pub mod codec;

use crate::clock::Clock;
use crate::{Driver, Session};
use famulus_model::HidInterface;
use std::time::Duration;

/// The least time between two commands to one interface: rivalcfg's delay.
/// Some mice, such as the Kinzu v2, hang when commands come faster.
pub const SPACING: Duration = Duration::from_millis(50);
/// How long a readback, battery or firmware answer may take.
pub const WAIT: Duration = Duration::from_millis(200);
/// How often a connection with a battery read is read again.
pub const POLL: Duration = Duration::from_secs(60);
/// How long after the last accepted write the save goes out.
pub const SAVE_AFTER: Duration = Duration::from_secs(2);

pub struct SteelSeries;

pub static STEELSERIES: SteelSeries = SteelSeries;

impl Driver for SteelSeries {
    fn name(&self) -> &'static str {
        "steelseries"
    }

    fn claims(&self, interface: &HidInterface) -> bool {
        let _ = interface;
        todo!("claiming")
    }

    fn start(&self, interface: &HidInterface) -> Box<dyn Session> {
        let _ = interface;
        todo!("a session")
    }
}

impl SteelSeries {
    /// A session that takes its time from `clock`.
    pub fn start_with(&self, interface: &HidInterface, clock: Box<dyn Clock>) -> Box<dyn Session> {
        let _ = (interface, clock);
        todo!("a session")
    }
}
