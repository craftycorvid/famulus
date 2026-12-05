// SPDX-License-Identifier: GPL-3.0-or-later
// Compiles the device definitions (devices/**/*.toml) into static tables,
// and the tests' fixture (tests/fixtures/devices) into tables of its own.
// The compiler itself is build/compile.rs, which tests/compile.rs also uses.

use std::path::{Path, PathBuf};

include!("build/compile.rs");

fn main() {
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("set by Cargo"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("set by Cargo"));
    println!("cargo::rerun-if-changed=build/compile.rs");
    for (dir, tables) in [
        ("devices", "tables.rs"),
        ("tests/fixtures/devices", "fixture_tables.rs"),
    ] {
        println!("cargo::rerun-if-changed={dir}");
        let files = read_dir(&root.join(dir));
        for (name, _) in &files {
            println!("cargo::rerun-if-changed={dir}/{name}");
        }
        match compile(&files) {
            Ok(source) => std::fs::write(out.join(tables), source).expect("writing the tables"),
            Err(error) => {
                eprintln!("{dir}/{error}");
                println!("cargo::error={dir}/{error}");
                std::process::exit(1);
            }
        }
    }
}

/// Every `.toml` under `dir`, by its path from `dir` with `/` separators,
/// sorted, so the tables don't depend on the file system's order.
fn read_dir(dir: &Path) -> Vec<(String, String)> {
    fn walk(dir: &Path, prefix: &str, files: &mut Vec<(String, String)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let entry = entry.expect("reading the definitions");
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if path.is_dir() {
                walk(&path, &format!("{prefix}{name}/"), files);
            } else if name.ends_with(".toml") {
                let text = std::fs::read_to_string(&path).expect("reading a definition");
                files.push((format!("{prefix}{name}"), text));
            }
        }
    }
    let mut files = Vec::new();
    walk(dir, "", &mut files);
    files.sort();
    files
}
