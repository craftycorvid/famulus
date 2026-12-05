// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn args(list: &[&str]) -> Option<Args> {
    parse(&list.iter().map(OsString::from).collect::<Vec<_>>())
}

fn run(tray: bool, demo: bool, record: Option<&str>) -> Option<Args> {
    Some(Args::Run {
        tray,
        demo,
        record: record.map(PathBuf::from),
    })
}

#[test]
fn run_flags_combine_in_any_order() {
    assert_eq!(args(&[]), run(true, false, None));
    assert_eq!(args(&["--no-tray"]), run(false, false, None));
    assert_eq!(args(&["--demo"]), run(true, true, None));
    assert_eq!(args(&["--no-tray", "--demo"]), run(false, true, None));
    assert_eq!(args(&["--demo", "--no-tray"]), run(false, true, None));
    assert_eq!(args(&["--record", "rec"]), run(true, false, Some("rec")));
    assert_eq!(
        args(&["--record", "rec", "--no-tray"]),
        run(false, false, Some("rec"))
    );
    assert_eq!(
        args(&["--no-tray", "--record", "rec"]),
        run(false, false, Some("rec"))
    );
}

#[test]
fn version_and_help_stand_alone() {
    assert_eq!(args(&["--version"]), Some(Args::Version));
    assert_eq!(args(&["-V"]), Some(Args::Version));
    assert_eq!(args(&["--help"]), Some(Args::Help));
    assert_eq!(args(&["-h"]), Some(Args::Help));
    assert_eq!(args(&["--help", "--demo"]), None);
}

#[test]
fn anything_else_is_a_usage_error() {
    for bad in [
        &["--demo", "--demo"][..],
        &["--no-tray", "--no-tray"],
        &["--record"],
        &["--record", "a", "--record", "b"],
        &["--record", "--demo"],
        &["--bogus"],
        &["demo"],
    ] {
        assert_eq!(args(bad), None, "{bad:?}");
    }
}

#[test]
fn recording_the_demo_is_a_usage_error() {
    // The demo has no HID traffic to record.
    assert_eq!(args(&["--demo", "--record", "rec"]), None);
}
