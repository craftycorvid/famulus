// SPDX-License-Identifier: GPL-3.0-or-later
//! The daemon's state: `devices.json`, holding each device's stored values
//! (`host` values, and the last-written values of write-only settings).
//!
//! JSON, not TOML: values can be null, and only the daemon writes this file
//! (DESIGN P7). It's read once at startup, and written atomically (a
//! temporary file, then a rename) once changes have been quiet for a second,
//! and once more on Quit.

#![allow(dead_code)] // used by the device manager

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
    MacOs,
    Windows,
}

impl Os {
    pub const CURRENT: Os = if cfg!(target_os = "macos") {
        Os::MacOs
    } else if cfg!(windows) {
        Os::Windows
    } else {
        Os::Linux
    };
}

/// Where the state file lives: `FAMULUS_CONFIG_DIR`, otherwise each OS's
/// place for settings. `None` if the environment names no such place.
pub fn config_dir(os: Os, var: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let _ = (os, var);
    todo!("store::config_dir")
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
    /// When the oldest unsaved change was made... or rather the latest: the
    /// write waits for [`QUIET`] after it.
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
        let _ = dir;
        todo!("Store::open")
    }

    /// A device's stored values.
    pub fn values(&self, id: &str) -> Map<String, Value> {
        let _ = id;
        todo!("Store::values")
    }

    /// Stores a value. The write waits until changes have been quiet for [`QUIET`].
    pub fn set(&mut self, id: &str, name: &str, setting: &str, value: Value, now: Instant) {
        let _ = (id, name, setting, value, now);
        todo!("Store::set")
    }

    /// When the unsaved changes should be written, if there are any.
    pub fn deadline(&self) -> Option<Instant> {
        todo!("Store::deadline")
    }

    /// Writes unsaved changes, if any, through a temporary file and a rename,
    /// so the file is never half-written.
    pub fn flush(&mut self) -> io::Result<()> {
        todo!("Store::flush")
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
