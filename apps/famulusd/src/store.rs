// SPDX-License-Identifier: GPL-3.0-or-later
//! The daemon's state: `devices.json`, holding each device's stored values
//! (`host` values, and the last-written values of write-only settings).
//!
//! JSON, not TOML: values can be null, and only the daemon writes this file
//! (DESIGN P7). It's read once at startup, and written atomically (a
//! temporary file, then a rename) once changes have been quiet for a second,
//! and once more on Quit.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const FILE: &str = "devices.json";

/// How long changes must stay quiet before they're written.
pub const QUIET: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    Mac,
    Windows,
}

impl Os {
    pub const CURRENT: Os = if cfg!(target_os = "macos") {
        Os::Mac
    } else if cfg!(windows) {
        Os::Windows
    } else {
        Os::Linux
    };
}

/// Where the state file lives: `FAMULUS_CONFIG_DIR`, otherwise each OS's
/// place for settings. `None` if the environment names no such place.
pub fn config_dir(os: Os, var: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |name: &str| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = set("FAMULUS_CONFIG_DIR") {
        return Some(dir);
    }
    match os {
        // Absolute by Linux's rules, not the host's: on Windows "/home/a"
        // isn't absolute, and the tests compute every OS's directory.
        Os::Linux => set("XDG_CONFIG_HOME")
            .filter(|dir| dir.as_os_str().as_encoded_bytes().starts_with(b"/"))
            .or_else(|| set("HOME").map(|home| home.join(".config")))
            .map(|dir| dir.join("famulus")),
        Os::Mac => set("HOME").map(|home| {
            home.join("Library")
                .join("Application Support")
                .join("boo.corvid.famulus")
        }),
        Os::Windows => set("APPDATA").map(|dir| dir.join("famulus")),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// The device's name, for people reading the file.
    pub name: String,
    pub values: Map<String, Value>,
}

#[derive(Serialize, Deserialize)]
struct StateFile {
    version: u32,
    devices: BTreeMap<String, Entry>,
}

pub struct Store {
    /// `None`: in memory only, never written.
    dir: Option<PathBuf>,
    devices: BTreeMap<String, Entry>,
    /// When the latest unsaved change was made; the write waits for
    /// [`QUIET`] after it.
    changed: Option<Instant>,
}

impl Store {
    /// A store that never touches the disk (`--demo` without `FAMULUS_CONFIG_DIR`).
    pub fn memory() -> Store {
        Store {
            dir: None,
            devices: BTreeMap::new(),
            changed: None,
        }
    }

    /// Reads `<dir>/devices.json`. A missing file means nothing is stored yet;
    /// one that can't be read is renamed to `devices.json.bad-<unix time>`,
    /// with one log line, and the store starts empty.
    pub fn open(dir: &Path) -> Store {
        let path = dir.join(FILE);
        let devices = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<StateFile>(&text) {
                Ok(file) if file.version == 1 => file.devices,
                Ok(file) => {
                    set_aside(&path, &format!("version {} isn't 1", file.version));
                    BTreeMap::new()
                }
                Err(e) => {
                    set_aside(&path, &e.to_string());
                    BTreeMap::new()
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => {
                set_aside(&path, &e.to_string());
                BTreeMap::new()
            }
        };
        Store {
            dir: Some(dir.to_path_buf()),
            devices,
            changed: None,
        }
    }

    /// A device's stored values.
    pub fn values(&self, id: &str) -> Map<String, Value> {
        self.devices
            .get(id)
            .map(|entry| entry.values.clone())
            .unwrap_or_default()
    }

    /// Whether the device has an entry, even one with no values.
    pub fn has(&self, id: &str) -> bool {
        self.devices.contains_key(id)
    }

    /// Records a device as seen, with no values, if it isn't already.
    pub fn touch(&mut self, id: &str, name: &str, now: Instant) {
        if self.has(id) {
            return;
        }
        self.devices.insert(
            id.into(),
            Entry {
                name: name.into(),
                values: Map::new(),
            },
        );
        self.changed = Some(now);
    }

    /// Stores a value. The write waits until changes have been quiet for [`QUIET`].
    pub fn set(&mut self, id: &str, name: &str, setting: &str, value: Value, now: Instant) {
        let entry = self.devices.entry(id.to_string()).or_default();
        if entry.name == name && entry.values.get(setting) == Some(&value) {
            return;
        }
        entry.name = name.into();
        entry.values.insert(setting.into(), value);
        self.changed = Some(now);
    }

    /// When the unsaved changes should be written, if there are any.
    pub fn deadline(&self) -> Option<Instant> {
        self.dir.as_ref()?;
        self.changed.map(|changed| changed + QUIET)
    }

    /// Writes unsaved changes, if any, through a temporary file and a rename,
    /// so the file is never half-written.
    pub fn flush(&mut self) -> io::Result<()> {
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        if self.changed.is_none() {
            return Ok(());
        }
        let file = StateFile {
            version: 1,
            devices: self.devices.clone(),
        };
        let mut text = serde_json::to_string_pretty(&file).map_err(io::Error::other)?;
        text.push('\n');
        std::fs::create_dir_all(dir)?;
        let temporary = dir.join(format!("{FILE}.tmp"));
        let written = (|| {
            let mut out = std::fs::File::create(&temporary)?;
            io::Write::write_all(&mut out, text.as_bytes())?;
            out.sync_all()?;
            drop(out);
            std::fs::rename(&temporary, dir.join(FILE))
        })();
        if written.is_err() && temporary.is_file() {
            let _ = std::fs::remove_file(&temporary);
        }
        written?;
        self.changed = None;
        Ok(())
    }
}

/// Renames a state file that can't be read, so the daemon can start empty
/// without losing it.
fn set_aside(path: &Path, why: &str) {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let bad = path.with_file_name(format!("{FILE}.bad-{stamp}"));
    match std::fs::rename(path, &bad) {
        Ok(()) => eprintln!(
            "famulusd: can't read {} ({why}); moved it to {} and starting with nothing stored",
            path.display(),
            bad.display()
        ),
        Err(e) => eprintln!(
            "famulusd: can't read {} ({why}), nor move it aside ({e}); starting with nothing stored",
            path.display()
        ),
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
