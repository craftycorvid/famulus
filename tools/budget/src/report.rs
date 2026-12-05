// SPDX-License-Identifier: GPL-3.0-or-later
//! Turning samples into a table and checking it against budgets: no OS here.

use serde::Deserialize;

/// One reading of a process's counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sample {
    pub resident_kib: u64,
    /// Memory only this process uses (Linux RssAnon, macOS phys_footprint, Windows PrivateUsage).
    pub private_kib: u64,
    /// User plus system CPU time since the process started.
    pub cpu_ms: u64,
    /// Voluntary context switches over all threads, where the OS counts them (Linux).
    pub wakeups: Option<u64>,
    pub threads: u64,
}

/// One process over the idle window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub label: String,
    pub resident_kib: u64,
    pub private_kib: u64,
    pub idle_cpu_ms: u64,
    pub idle_wakeups: Option<u64>,
    pub threads: u64,
}

impl Row {
    /// Memory and threads as of `second`; CPU and wake-ups spent between the two.
    pub fn between(label: &str, first: &Sample, second: &Sample) -> Row {
        Row {
            label: label.into(),
            resident_kib: second.resident_kib,
            private_kib: second.private_kib,
            idle_cpu_ms: second.cpu_ms.saturating_sub(first.cpu_ms),
            idle_wakeups: first
                .wakeups
                .zip(second.wakeups)
                .map(|(a, b)| b.saturating_sub(a)),
            threads: second.threads,
        }
    }
}

fn mib(kib: u64) -> String {
    format!("{:.1} MiB", kib as f64 / 1024.0)
}

pub fn markdown(title: &str, rows: &[Row]) -> String {
    let mut out = format!(
        "### {title}\n\n\
         | Process | Resident | Private | Idle CPU | Idle wake-ups | Threads |\n\
         |---|---:|---:|---:|---:|---:|\n"
    );
    for r in rows {
        let wakeups = r.idle_wakeups.map_or("—".to_owned(), |w| w.to_string());
        out += &format!(
            "| {} | {} | {} | {} ms | {wakeups} | {} |\n",
            r.label,
            mib(r.resident_kib),
            mib(r.private_kib),
            r.idle_cpu_ms,
            r.threads
        );
    }
    out
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budgets {
    linux: Limits,
    macos: Limits,
    windows: Limits,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub resident_kib: u64,
    pub private_kib: u64,
    pub idle_cpu_ms: u64,
    pub idle_wakeups: Option<u64>,
}

impl Budgets {
    /// `os` as in `std::env::consts::OS`.
    pub fn for_os(&self, os: &str) -> Option<&Limits> {
        match os {
            "linux" => Some(&self.linux),
            "macos" => Some(&self.macos),
            "windows" => Some(&self.windows),
            _ => None,
        }
    }
}

pub fn parse_budgets(text: &str) -> Result<Budgets, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}

/// Each limit the row exceeds, as a sentence. Limits are inclusive.
pub fn breaches(row: &Row, limits: &Limits) -> Vec<String> {
    let mut out = Vec::new();
    if row.resident_kib > limits.resident_kib {
        out.push(format!(
            "resident {} is over its budget of {}",
            mib(row.resident_kib),
            mib(limits.resident_kib)
        ));
    }
    if row.private_kib > limits.private_kib {
        out.push(format!(
            "private {} is over its budget of {}",
            mib(row.private_kib),
            mib(limits.private_kib)
        ));
    }
    if row.idle_cpu_ms > limits.idle_cpu_ms {
        out.push(format!(
            "idle CPU {} ms is over its budget of {} ms",
            row.idle_cpu_ms, limits.idle_cpu_ms
        ));
    }
    if let (Some(wakeups), Some(limit)) = (row.idle_wakeups, limits.idle_wakeups)
        && wakeups > limit
    {
        out.push(format!(
            "idle wake-ups {wakeups} is over its budget of {limit}"
        ));
    }
    out
}

#[cfg(test)]
#[path = "report_tests.rs"]
mod tests;
