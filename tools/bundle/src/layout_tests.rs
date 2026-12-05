// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};

fn scratch() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "famulus-bundle-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Stand-ins for the three release binaries.
fn binaries(dir: &Path) -> PathBuf {
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    for name in EXECUTABLES {
        let path = bin.join(name);
        fs::write(&path, format!("#!/bin/sh\necho {name}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    bin
}

#[test]
fn the_bundle_holds_the_three_executables_and_the_info_plist() {
    let dir = scratch();
    let app = dir.join("Famulus.app");
    create_bundle(&binaries(&dir), &app, "<plist/>\n").unwrap();
    for name in EXECUTABLES {
        let path = app.join("Contents/MacOS").join(name);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("#!/bin/sh\necho {name}\n")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o111,
                0o111,
                "{name} is executable"
            );
        }
    }
    assert_eq!(
        fs::read_to_string(app.join("Contents/Info.plist")).unwrap(),
        "<plist/>\n"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_existing_bundle_is_replaced() {
    let dir = scratch();
    let app = dir.join("Famulus.app");
    fs::create_dir_all(app.join("Contents/Stale")).unwrap();
    create_bundle(&binaries(&dir), &app, "<plist/>\n").unwrap();
    assert!(!app.join("Contents/Stale").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn only_an_app_directory_is_ever_replaced() {
    let dir = scratch();
    let precious = dir.join("precious");
    fs::create_dir_all(&precious).unwrap();
    assert!(create_bundle(&binaries(&dir), &precious, "<plist/>\n").is_err());
    assert!(precious.exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_binary_is_an_error() {
    let dir = scratch();
    let bin = binaries(&dir);
    fs::remove_file(bin.join("famulusctl")).unwrap();
    let err = create_bundle(&bin, &dir.join("Famulus.app"), "<plist/>\n").unwrap_err();
    assert!(err.to_string().contains("famulusctl"), "{err}");
    let _ = fs::remove_dir_all(&dir);
}
