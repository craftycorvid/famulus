// SPDX-License-Identifier: GPL-3.0-or-later
//! famulus-bundle's command line.

use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_famulus-bundle"))
        .args(args)
        .output()
        .expect("run famulus-bundle")
}

#[test]
fn bad_arguments_are_a_usage_error() {
    for args in [
        &[][..],
        &["--bin-dir", "x"],
        &["--bin-dir", "x", "--out", "y.app", "--build", "-3"],
        &["--bogus"],
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).starts_with("usage: famulus-bundle"),
            "{args:?}"
        );
    }
}

#[test]
fn it_builds_a_bundle_with_the_workspace_version() {
    let dir = std::env::temp_dir().join(format!("famulus-bundle-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for name in ["famulus", "famulusd", "famulusctl"] {
        std::fs::write(bin.join(name), name).unwrap();
    }
    let app = dir.join("Famulus.app");
    let out = run(&[
        "--bin-dir",
        bin.to_str().unwrap(),
        "--out",
        app.to_str().unwrap(),
        "--build",
        "7",
    ]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).unwrap();
    let short = env!("CARGO_PKG_VERSION").split(['-', '+']).next().unwrap();
    assert!(
        plist.contains(&format!("<string>{short}</string>")),
        "{plist}"
    );
    assert!(
        plist.contains("<key>CFBundleVersion</key>\n\t<string>7</string>"),
        "{plist}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
