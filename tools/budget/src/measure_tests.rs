// SPDX-License-Identifier: GPL-3.0-or-later
//! Samples this test process, which exists on every OS.

use super::*;
use std::time::{Duration, Instant};

#[test]
fn sampling_this_process_gives_memory_threads_and_cpu() {
    let first = sample(std::process::id()).expect("sample");
    assert!(first.resident_kib > 0 && first.private_kib > 0, "{first:?}");
    assert!(first.threads >= 1, "{first:?}");
    assert_eq!(
        first.wakeups.is_some(),
        cfg!(target_os = "linux"),
        "{first:?}"
    );

    // Burn 300 ms of CPU; the counter must see most of it.
    let start = Instant::now();
    let mut x: u64 = 1;
    while start.elapsed() < Duration::from_millis(300) {
        x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(1));
    }
    let second = sample(std::process::id()).expect("sample");
    let burned = second.cpu_ms - first.cpu_ms;
    assert!(
        (150..=2000).contains(&burned),
        "measured {burned} ms of CPU for 300 ms of work"
    );
}

#[test]
fn sampling_a_process_that_does_not_exist_fails() {
    assert!(sample(u32::MAX - 1).is_err());
}
