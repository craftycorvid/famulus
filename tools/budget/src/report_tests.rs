// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn sample(
    resident_kib: u64,
    private_kib: u64,
    cpu_ms: u64,
    wakeups: Option<u64>,
    threads: u64,
) -> Sample {
    Sample {
        resident_kib,
        private_kib,
        cpu_ms,
        wakeups,
        threads,
    }
}

#[test]
fn a_row_takes_memory_from_the_second_sample_and_the_difference_in_cpu_and_wakeups() {
    let row = Row::between(
        "famulusd",
        &sample(4000, 1000, 50, Some(30), 7),
        &sample(4096, 1024, 52, Some(33), 6),
    );
    assert_eq!(
        row,
        Row {
            label: "famulusd".into(),
            resident_kib: 4096,
            private_kib: 1024,
            idle_cpu_ms: 2,
            idle_wakeups: Some(3),
            threads: 6
        }
    );
    let row = Row::between("x", &sample(1, 1, 5, None, 1), &sample(1, 1, 5, None, 1));
    assert_eq!((row.idle_cpu_ms, row.idle_wakeups), (0, None));
}

#[test]
fn the_markdown_table_has_one_row_per_process() {
    let rows = [
        Row::between(
            "famulusd",
            &sample(0, 0, 0, Some(0), 0),
            &sample(3277, 1229, 1, Some(2), 6),
        ),
        Row::between(
            "famulus (software)",
            &sample(0, 0, 0, None, 0),
            &sample(40960, 20480, 12, None, 9),
        ),
    ];
    assert_eq!(
        markdown("Idle on linux, 10 s window", &rows),
        "\
### Idle on linux, 10 s window

| Process | Resident | Private | Idle CPU | Idle wake-ups | Threads |
|---|---:|---:|---:|---:|---:|
| famulusd | 3.2 MiB | 1.2 MiB | 1 ms | 2 | 6 |
| famulus (software) | 40.0 MiB | 20.0 MiB | 12 ms | — | 9 |
"
    );
}

#[test]
fn every_limit_over_budget_is_reported() {
    let limits = Limits {
        resident_kib: 8192,
        private_kib: 2048,
        idle_cpu_ms: 5,
        idle_wakeups: Some(10),
    };
    let ok = Row::between(
        "famulusd",
        &sample(0, 0, 0, Some(0), 0),
        &sample(8192, 2048, 5, Some(10), 6),
    );
    assert!(breaches(&ok, &limits).is_empty(), "limits are inclusive");
    let bad = Row::between(
        "famulusd",
        &sample(0, 0, 0, Some(0), 0),
        &sample(9000, 2049, 6, Some(11), 6),
    );
    assert_eq!(
        breaches(&bad, &limits),
        [
            "resident 8.8 MiB is over its budget of 8.0 MiB",
            "private 2.0 MiB is over its budget of 2.0 MiB",
            "idle CPU 6 ms is over its budget of 5 ms",
            "idle wake-ups 11 is over its budget of 10",
        ]
    );
    // An OS that can't count wake-ups isn't held to a wake-up budget.
    let unknown = Row::between(
        "famulusd",
        &sample(0, 0, 0, None, 0),
        &sample(1, 1, 0, None, 1),
    );
    assert!(breaches(&unknown, &limits).is_empty());
}

#[test]
fn the_committed_budgets_cover_all_three_oses() {
    let budgets = parse_budgets(include_str!("../budgets.toml")).unwrap();
    for os in ["linux", "macos", "windows"] {
        let limits = budgets
            .for_os(os)
            .unwrap_or_else(|| panic!("no budget for {os}"));
        assert!(limits.resident_kib > 0 && limits.private_kib > 0, "{os}");
    }
    assert!(
        budgets.for_os("linux").unwrap().idle_wakeups.is_some(),
        "Linux counts wake-ups"
    );
    assert!(budgets.for_os("plan9").is_none());
}

#[test]
fn unknown_keys_in_budgets_are_an_error() {
    let text = "[linux]\nresident_kib = 1\nprivate_kib = 1\nidle_cpu_ms = 1\nidle_wakeups = 1\nrss = 3\n\
                [macos]\nresident_kib = 1\nprivate_kib = 1\nidle_cpu_ms = 1\n\
                [windows]\nresident_kib = 1\nprivate_kib = 1\nidle_cpu_ms = 1\n";
    assert!(parse_budgets(text).unwrap_err().contains("rss"));
}
