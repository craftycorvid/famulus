// SPDX-License-Identifier: GPL-3.0-or-later
//! famulusctl's command line, and what it does when no daemon is running.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_famulusctl"))
        .args(args)
        // An endpoint nobody listens on, so no test can reach a real daemon.
        .env("FAMULUS_SOCKET", nowhere())
        .output()
        .expect("failed to run famulusctl")
}

fn nowhere() -> String {
    if cfg!(windows) {
        format!(r"\\.\pipe\famulusctl-test-nowhere-{}", std::process::id())
    } else {
        let dir =
            std::env::temp_dir().join(format!("famulusctl-test-nowhere-{}", std::process::id()));
        dir.join("famulusd.sock").to_string_lossy().into_owned()
    }
}

#[test]
fn version_flags_print_name_and_version() {
    for flag in ["--version", "-V"] {
        let out = run(&[flag]);
        assert_eq!(out.status.code(), Some(0), "{flag}: exit code");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            concat!("famulusctl ", env!("CARGO_PKG_VERSION"), "\n"),
            "{flag}: stdout"
        );
        assert!(out.stderr.is_empty(), "{flag}: stderr should be empty");
    }
}

#[test]
fn help_prints_usage_to_stdout() {
    let out = run(&["--help"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("usage: famulusctl"));
}

#[test]
fn anything_else_is_a_usage_error() {
    for args in [
        &[][..],
        &["--bogus"],
        &["--version", "extra"],
        &["list", "extra"],
        &["frobnicate"],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: exit code");
        assert!(
            String::from_utf8_lossy(&out.stderr).starts_with("usage: famulusctl"),
            "{args:?}: stderr should start with the usage line"
        );
        assert!(out.stdout.is_empty(), "{args:?}: stdout should be empty");
    }
}

#[test]
fn without_a_daemon_every_command_exits_1_with_one_line() {
    for command in ["status", "list", "watch"] {
        let out = run(&[command]);
        assert_eq!(out.status.code(), Some(1), "{command}: exit code");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            stderr.lines().count(),
            1,
            "{command}: one line, got {stderr:?}"
        );
        assert!(stderr.contains("isn't running"), "{command}: {stderr:?}");
        assert!(out.stdout.is_empty(), "{command}: stdout should be empty");
    }
}
