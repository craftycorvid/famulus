// SPDX-License-Identifier: GPL-3.0-or-later
//! The one-time import of rivalcfg's last-written values (P7).

use serde_json::{Map, Value};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// What an import found: values in Famulus form, and a line for each value
/// it dropped.
#[derive(Debug, Default)]
pub struct Imported {
    pub values: Map<String, Value>,
    pub warnings: Vec<String>,
}

/// Where rivalcfg keeps its settings, with `var` reading the environment:
/// `$XDG_CONFIG_HOME/rivalcfg` when that's set and not empty, otherwise
/// `~/.config/rivalcfg`, on every OS.
pub fn rivalcfg_dir(var: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let _ = var;
    todo!("rivalcfg's directory")
}

/// rivalcfg's last-written values for the model `key`, from `dir`. Only
/// reads.
pub fn import(dir: &Path, key: &str) -> Imported {
    let _ = (dir, key);
    todo!("importing")
}
