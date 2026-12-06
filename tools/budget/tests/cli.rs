// SPDX-License-Identifier: GPL-3.0-or-later
//! famulus-budget end to end, against the real famulusd that `cargo test
//! --workspace` builds next to it, with a short window to keep tests quick.
//! The daemon always runs as `--demo`: in real mode it would open whatever
//! devices are plugged in, and tests never touch hardware.

use std::path::PathBuf;
use std::process::{Command, Output};

fn budget(args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_famulus-budget"));
    // The daemon inherits this: whatever it keeps stays in a temporary directory.
    command
        .args(args)
        .env_remove("GITHUB_STEP_SUMMARY")
        .env("FAMULUS_CONFIG_DIR", scratch("config"));
    for (key, value) in env {
        command.env(key, value);
    }
    command.output().expect("run famulus-budget")
}

fn famulusd() -> String {
    let path = PathBuf::from(env!("CARGO_BIN_EXE_famulus-budget"))
        .with_file_name(format!("famulusd{}", std::env::consts::EXE_SUFFIX));
    assert!(
        path.exists(),
        "{} is missing: run `cargo test --workspace`, which builds it",
        path.display()
    );
    path.to_string_lossy().into_owned()
}

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("famulus-budget-test-{}-{name}", std::process::id()))
}

/// Budgets so large that no measurement can break them. They set no wake-up
/// limit: the demo's would be 0, which a daemon measured from its first
/// second can break.
fn roomy_budgets() -> String {
    let limits = "resident_kib = 100000000\nprivate_kib = 100000000\nidle_cpu_ms = 100000000\n";
    format!("[linux]\n{limits}[macos]\n{limits}[windows]\n{limits}")
}

#[test]
fn bad_arguments_are_a_usage_error() {
    for args in [
        &[][..],
        &["--bogus"],
        &["famulusd", "--settle"],
        &["famulusd", "--window", "x"],
    ] {
        let out = budget(args, &[]);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).starts_with("usage: famulus-budget"),
            "{args:?}"
        );
    }
}

#[test]
fn a_daemon_that_cannot_start_is_an_error() {
    let out = budget(&["/nonexistent/famulusd"], &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("/nonexistent/famulusd"));
}

#[test]
fn it_measures_the_daemon_and_writes_the_step_summary() {
    let summary = scratch("summary.md");
    let _ = std::fs::remove_file(&summary);
    // Limits nothing can reach: this test is about the table and the summary.
    // A debug daemon measured from its first seconds isn't what budgets.toml is
    // for (that's the release daemon, settled; CI's `budget` job checks it).
    let budgets = scratch("roomy.toml");
    std::fs::write(&budgets, roomy_budgets()).unwrap();
    let out = budget(
        &[
            &famulusd(),
            "--no-tray",
            "--demo",
            "--label",
            "famulusd (test)",
            "--settle",
            "0",
            "--window",
            "1",
            "--budgets",
            budgets.to_str().unwrap(),
        ],
        &[("GITHUB_STEP_SUMMARY", summary.to_str().unwrap())],
    );
    let _ = std::fs::remove_file(&budgets);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(stdout.contains("| Process | Resident |"), "{stdout}");
    assert!(stdout.contains("| famulusd (test) | "), "{stdout}");
    assert!(
        stdout.contains("0 s to settle, then a 1 s window"),
        "{stdout}"
    );
    assert_eq!(
        std::fs::read_to_string(&summary).unwrap(),
        stdout,
        "the summary gets the same table"
    );
    let _ = std::fs::remove_file(&summary);
}

#[test]
fn going_over_budget_fails_and_says_why() {
    let budgets = scratch("tiny.toml");
    std::fs::write(
        &budgets,
        "[linux]\nresident_kib = 1\nprivate_kib = 1\nidle_cpu_ms = 100000\nidle_wakeups = 100000\n\
         [macos]\nresident_kib = 1\nprivate_kib = 1\nidle_cpu_ms = 100000\n\
         [windows]\nresident_kib = 1\nprivate_kib = 1\nidle_cpu_ms = 100000\n",
    )
    .unwrap();
    let out = budget(
        &[
            &famulusd(),
            "--no-tray",
            "--demo",
            "--settle",
            "0",
            "--window",
            "1",
            "--budgets",
            budgets.to_str().unwrap(),
        ],
        &[],
    );
    let _ = std::fs::remove_file(&budgets);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("resident") && stderr.contains("over its budget"),
        "{stderr}"
    );
}
