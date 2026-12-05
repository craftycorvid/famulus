// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn lowering_priority_succeeds() {
    lower().expect("lower priority");
    for_this_thread();
}

#[cfg(target_os = "linux")]
#[test]
fn linux_runs_at_nice_10() {
    // Linux nice values are per thread; `lower` changes the calling thread,
    // and threads spawned afterwards inherit it.
    lower().unwrap();
    // SAFETY: getpriority has no memory-safety preconditions.
    let nice = unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) };
    assert_eq!(nice, 10);
    let child = std::thread::spawn(|| {
        // SAFETY: as above.
        unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) }
    });
    assert_eq!(child.join().unwrap(), 10);
}
