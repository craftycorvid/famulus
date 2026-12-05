// SPDX-License-Identifier: GPL-3.0-or-later
//! Famulus.app's directory layout.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Copied from the build directory into `Contents/MacOS`. The first is the app's main executable.
pub const EXECUTABLES: [&str; 3] = ["famulus", "famulusd", "famulusctl"];

/// Creates `app` (replacing any earlier bundle there) from the binaries in `bin_dir`.
pub fn create_bundle(bin_dir: &Path, app: &Path, info_plist: &str) -> io::Result<()> {
    if app.extension().and_then(|e| e.to_str()) != Some("app") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{} doesn't end in .app; refusing to replace it",
                app.display()
            ),
        ));
    }
    let sources: Vec<PathBuf> = EXECUTABLES.iter().map(|name| bin_dir.join(name)).collect();
    if let Some(missing) = sources.iter().find(|path| !path.is_file()) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} is missing", missing.display()),
        ));
    }
    if app.exists() {
        fs::remove_dir_all(app)?;
    }
    let macos = app.join("Contents").join("MacOS");
    fs::create_dir_all(&macos)?;
    for (name, source) in EXECUTABLES.iter().zip(&sources) {
        // fs::copy keeps the permission bits, so the executables stay executable.
        fs::copy(source, macos.join(name))?;
    }
    fs::write(app.join("Contents").join("Info.plist"), info_plist)
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
