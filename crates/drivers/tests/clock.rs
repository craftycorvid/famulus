// SPDX-License-Identifier: GPL-3.0-or-later
//! The real clock.

use famulus_drivers::clock::{Clock, SystemClock};
use std::time::{Duration, Instant};

#[test]
fn the_system_clock_is_the_time_and_sleeps_for_real() {
    let mut clock = SystemClock;
    let before = Instant::now();
    let now = clock.now();
    assert!(now >= before && now <= Instant::now());
    clock.sleep(Duration::from_millis(20));
    assert!(clock.now() - now >= Duration::from_millis(20));
}
