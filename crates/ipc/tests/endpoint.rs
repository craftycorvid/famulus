// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the daemon listens.

use famulus_ipc::Endpoint;
use std::ffi::OsString;

#[test]
fn an_override_is_used_verbatim() {
    let ep = Endpoint::resolve(Some(OsString::from("/somewhere/else.sock"))).unwrap();
    assert_eq!(ep.path().to_str(), Some("/somewhere/else.sock"));
    assert_eq!(
        ep.private_dir(),
        None,
        "an override must never chmod its directory"
    );
}

#[test]
fn an_empty_override_is_ignored() {
    let ep = Endpoint::resolve(Some(OsString::new())).unwrap();
    assert_eq!(ep, Endpoint::default_for_user().unwrap());
}

#[cfg(target_os = "linux")]
#[test]
fn linux_default_lives_in_the_runtime_dir() {
    let ep = Endpoint::default_for_user().unwrap();
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").expect("tests need XDG_RUNTIME_DIR");
    let dir = std::path::Path::new(&runtime).join("famulus");
    assert_eq!(ep.path(), dir.join("famulusd.sock"));
    assert_eq!(ep.private_dir(), Some(dir.as_path()));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_default_lives_in_the_per_user_temp_dir() {
    let ep = Endpoint::default_for_user().unwrap();
    let dir = std::env::temp_dir().join("famulus");
    assert_eq!(ep.path(), dir.join("famulusd.sock"));
    assert_eq!(ep.private_dir(), Some(dir.as_path()));
}

#[cfg(windows)]
#[test]
fn windows_default_is_a_per_user_named_pipe() {
    let ep = Endpoint::default_for_user().unwrap();
    let name = ep.path().to_str().unwrap();
    assert!(name.starts_with(r"\\.\pipe\famulusd-S-1-"), "{name}");
    assert_eq!(ep.private_dir(), None);
}

#[test]
fn the_window_listens_next_to_the_daemon_under_the_same_rules() {
    let daemon = Endpoint::default_for_user().unwrap();
    let ui = daemon.for_ui();
    let mut expected = daemon.path().as_os_str().to_owned();
    expected.push("-ui");
    assert_eq!(ui.path().as_os_str(), expected);
    assert_eq!(
        ui.private_dir(),
        daemon.private_dir(),
        "the same 0700 directory on Linux and macOS"
    );
}

#[test]
fn an_overridden_endpoint_moves_the_windows_too() {
    let daemon = Endpoint::resolve(Some(OsString::from("/somewhere/else.sock"))).unwrap();
    let ui = daemon.for_ui();
    assert_eq!(ui.path().to_str(), Some("/somewhere/else.sock-ui"));
    assert_eq!(ui.private_dir(), None);
}

#[cfg(windows)]
#[test]
fn the_windows_pipe_is_per_user_too() {
    let ui = Endpoint::default_for_user().unwrap().for_ui();
    let name = ui.path().to_str().unwrap();
    assert!(name.starts_with(r"\\.\pipe\famulusd-S-1-"), "{name}");
    assert!(name.ends_with("-ui"), "{name}");
}
