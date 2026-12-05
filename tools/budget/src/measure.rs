// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading another process's memory, CPU time, wake-ups and threads.

pub use imp::sample;

#[cfg(target_os = "linux")]
mod imp {
    use crate::report::Sample;
    use std::fs;
    use std::io;

    /// `/proc`: VmRSS and RssAnon, utime + stime, and voluntary context
    /// switches summed over every thread.
    pub fn sample(pid: u32) -> io::Result<Sample> {
        let status = fs::read_to_string(format!("/proc/{pid}/status"))?;
        let field = |name: &str| -> io::Result<u64> {
            status
                .lines()
                .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))
                .and_then(|v| v.split_whitespace().next()?.parse().ok())
                .ok_or_else(|| io::Error::other(format!("no {name} in /proc/{pid}/status")))
        };
        let stat = fs::read_to_string(format!("/proc/{pid}/stat"))?;
        // Fields after the parenthesised command name, which may itself contain spaces.
        let after = stat
            .rsplit_once(") ")
            .map(|(_, rest)| rest)
            .unwrap_or_default();
        let fields: Vec<&str> = after.split_whitespace().collect();
        // utime and stime are fields 14 and 15; `after` starts at field 3.
        let ticks: u64 = [11, 12]
            .iter()
            .filter_map(|&i| fields.get(i)?.parse::<u64>().ok())
            .sum();
        // SAFETY: sysconf has no memory-safety preconditions.
        let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;

        let mut wakeups = 0;
        let mut threads = 0;
        for task in fs::read_dir(format!("/proc/{pid}/task"))? {
            let Ok(status) = fs::read_to_string(task?.path().join("status")) else {
                continue; // the thread ended meanwhile
            };
            threads += 1;
            wakeups += status
                .lines()
                .find_map(|l| l.strip_prefix("voluntary_ctxt_switches:"))
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(0);
        }
        Ok(Sample {
            resident_kib: field("VmRSS")?,
            private_kib: field("RssAnon")?,
            cpu_ms: ticks * 1000 / hz,
            wakeups: Some(wakeups),
            threads,
        })
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use crate::report::Sample;
    use std::ffi::c_int;
    use std::io;

    #[repr(C)]
    struct Timebase {
        numer: u32,
        denom: u32,
    }

    unsafe extern "C" {
        // Declared here because libc's binding is deprecated in favour of the mach2 crate.
        fn mach_timebase_info(info: *mut Timebase) -> c_int;
    }

    /// `proc_pid_rusage`: resident size, phys_footprint (what Activity Monitor
    /// calls Memory) and CPU times, which are in Mach ticks on Apple silicon.
    pub fn sample(pid: u32) -> io::Result<Sample> {
        let pid = c_int::try_from(pid).map_err(|_| io::Error::from(io::ErrorKind::NotFound))?;
        // SAFETY: rusage_info_v2 is plain data; all-zero is valid.
        let mut usage: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
        // SAFETY: `usage` is a valid, writable rusage_info_v2, which is what flavor V2 writes.
        if unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, (&raw mut usage).cast()) } != 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut timebase = Timebase { numer: 0, denom: 0 };
        // SAFETY: `timebase` is a valid out-pointer.
        unsafe { mach_timebase_info(&mut timebase) };
        let ticks = u128::from(usage.ri_user_time + usage.ri_system_time);
        let nanos = ticks * u128::from(timebase.numer) / u128::from(timebase.denom.max(1));

        // SAFETY: proc_taskinfo is plain data; all-zero is valid.
        let mut task: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
        let size = size_of::<libc::proc_taskinfo>() as c_int;
        // SAFETY: `task` is a writable buffer of exactly `size` bytes.
        let written = unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDTASKINFO, 0, (&raw mut task).cast(), size)
        };
        if written != size {
            return Err(io::Error::last_os_error());
        }
        Ok(Sample {
            resident_kib: usage.ri_resident_size / 1024,
            private_kib: usage.ri_phys_footprint / 1024,
            cpu_ms: (nanos / 1_000_000) as u64,
            wakeups: None,
            threads: task.pti_threadnum as u64,
        })
    }
}

#[cfg(windows)]
mod imp {
    use crate::report::Sample;
    use std::io;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
    };

    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: we own this handle and close it once.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Working set, PrivateUsage (commit charge), GetProcessTimes, and a
    /// Toolhelp snapshot to count threads.
    pub fn sample(pid: u32) -> io::Result<Sample> {
        // SAFETY: no pointers; a null result is checked.
        let process =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid) };
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        let process = Handle(process);

        // SAFETY: plain data; all-zero is valid.
        let mut memory: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        memory.cb = size;
        // SAFETY: `memory` is a writable PROCESS_MEMORY_COUNTERS_EX of `size` bytes.
        if unsafe { GetProcessMemoryInfo(process.0, (&raw mut memory).cast(), size) } == 0 {
            return Err(io::Error::last_os_error());
        }

        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: four valid FILETIME out-pointers.
        if unsafe { GetProcessTimes(process.0, &mut created, &mut exited, &mut kernel, &mut user) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        let hundred_ns =
            |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);

        Ok(Sample {
            resident_kib: memory.WorkingSetSize as u64 / 1024,
            private_kib: memory.PrivateUsage as u64 / 1024,
            cpu_ms: (hundred_ns(kernel) + hundred_ns(user)) / 10_000,
            wakeups: None,
            threads: count_threads(pid)?,
        })
    }

    fn count_threads(pid: u32) -> io::Result<u64> {
        // SAFETY: no pointers; an invalid result is checked.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let snapshot = Handle(snapshot);
        // SAFETY: plain data; all-zero is valid.
        let mut entry: THREADENTRY32 = unsafe { std::mem::zeroed() };
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut count = 0;
        // SAFETY: `entry` is a valid THREADENTRY32 with dwSize set.
        let mut more = unsafe { Thread32First(snapshot.0, &mut entry) } != 0;
        while more {
            if entry.th32OwnerProcessID == pid {
                count += 1;
            }
            // SAFETY: as above.
            more = unsafe { Thread32Next(snapshot.0, &mut entry) } != 0;
        }
        Ok(count)
    }
}

#[cfg(test)]
#[path = "measure_tests.rs"]
mod tests;
