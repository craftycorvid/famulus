// SPDX-License-Identifier: GPL-3.0-or-later
//! The stub's command line: `--version` / `-V` succeed, anything else is a usage error.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_famulusctl"))
        .args(args)
        .output()
        .expect("failed to run famulusctl")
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
fn anything_else_is_a_usage_error() {
    for args in [&[][..], &["--bogus"], &["--version", "extra"]] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: exit code");
        assert!(
            String::from_utf8_lossy(&out.stderr).starts_with("usage: famulusctl"),
            "{args:?}: stderr should start with the usage line"
        );
        assert!(out.stdout.is_empty(), "{args:?}: stdout should be empty");
    }
}
