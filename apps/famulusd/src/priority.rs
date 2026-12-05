// SPDX-License-Identifier: GPL-3.0-or-later
//! Running politely in the background: the daemon yields to games.

use std::io;

/// Lowers the whole process's scheduling priority. Call it first thing in
/// `main`, before spawning threads (Linux applies nice per thread, and new
/// threads inherit it).
pub fn lower() -> io::Result<()> {
    imp::lower()?;
    for_this_thread();
    Ok(())
}

/// Per-thread hints that don't inherit (macOS QoS). Call at the top of each thread.
pub fn for_this_thread() {
    #[cfg(target_os = "macos")]
    // SAFETY: sets the calling thread's own QoS class; no pointers involved.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0);
    }
}

#[cfg(unix)]
mod imp {
    use std::io;

    /// nice 10: below normal, well above idle.
    pub fn lower() -> io::Result<()> {
        // SAFETY: setpriority has no memory-safety preconditions.
        if unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(windows)]
mod imp {
    use std::io;
    use windows_sys::Win32::System::Threading::{
        BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
        ProcessPowerThrottling, SetPriorityClass, SetProcessInformation,
    };

    /// Below-normal priority class, plus EcoQoS so Windows may run us on
    /// efficiency cores at low clock speeds.
    pub fn lower() -> io::Result<()> {
        // SAFETY: GetCurrentProcess returns a pseudo-handle valid for these calls.
        if unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        };
        // SAFETY: `state` is a valid PROCESS_POWER_THROTTLING_STATE and we pass its exact size.
        let ok = unsafe {
            SetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                (&raw const state).cast(),
                size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            )
        };
        // EcoQoS needs Windows 10 1709 or later; without it we just skip the hint.
        let _ = ok;
        Ok(())
    }
}

#[cfg(test)]
#[path = "priority_tests.rs"]
mod tests;
