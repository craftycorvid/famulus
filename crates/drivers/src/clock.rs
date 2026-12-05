// SPDX-License-Identifier: GPL-3.0-or-later
//! Time for sessions that pace themselves, so tests can drive it.

use std::time::{Duration, Instant};

/// Where a session gets the time, and how it waits.
pub trait Clock: Send {
    fn now(&self) -> Instant;
    /// Waits `duration`, holding up only the calling worker.
    fn sleep(&mut self, duration: Duration);
}

/// The real time.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        todo!("the system clock")
    }

    fn sleep(&mut self, duration: Duration) {
        let _ = duration;
        todo!("sleeping")
    }
}
