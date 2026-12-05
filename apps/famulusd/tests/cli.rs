// SPDX-License-Identifier: GPL-3.0-or-later
//! The daemon's command line: `--version` / `-V`, `--help`, and the run
//! flags `--no-tray`, `--demo` and `--record <dir>`; anything else is a usage
//! error. (Running the daemon is tests/daemon.rs's business.)

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_famulusd"))
        .args(args)
        .output()
        .expect("failed to run famulusd")
}

#[test]
fn version_flags_print_name_and_version() {
    for flag in ["--version", "-V"] {
        let out = run(&[flag]);
        assert_eq!(out.status.code(), Some(0), "{flag}: exit code");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            concat!("famulusd ", env!("CARGO_PKG_VERSION"), "\n"),
            "{flag}: stdout"
        );
        assert!(out.stderr.is_empty(), "{flag}: stderr should be empty");
    }
}

#[test]
fn help_prints_usage_to_stdout() {
    let out = run(&["--help"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("usage: famulusd"));
}

#[test]
fn help_warns_that_recordings_can_contain_serial_numbers() {
    let out = run(&["--help"]);
    let help = String::from_utf8_lossy(&out.stdout);
    for flag in ["--no-tray", "--demo", "--record"] {
        assert!(help.contains(flag), "{flag} in {help}");
    }
    assert!(help.contains("serial numbers"), "{help}");
}

#[test]
fn unknown_arguments_are_a_usage_error() {
    for args in [
        &["--bogus"][..],
        &["--version", "extra"],
        &["--no-tray", "x"],
        &["--demo", "--demo"],
        &["--record"],
        &["--demo", "--record", "x"],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: exit code");
        assert!(
            String::from_utf8_lossy(&out.stderr).starts_with("usage: famulusd"),
            "{args:?}: stderr should start with the usage line"
        );
        assert!(out.stdout.is_empty(), "{args:?}: stdout should be empty");
    }
}
