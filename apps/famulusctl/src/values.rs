// SPDX-License-Identifier: GPL-3.0-or-later
//! Setting values on the command line: each kind's short form, `--json`, and
//! the same short form back for printing.

use famulus_model::SettingSpec;
use serde_json::Value;

/// What `set` was given after the setting.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// No value: only an action takes none.
    Nothing,
    /// The kind's short form.
    Text(String),
    /// `--json <value>`: the whole value, as JSON.
    Json(String),
}

/// The value to write. Maps merge with `current`: keys left out keep their
/// value. The result is validated, so an invalid value never reaches the daemon.
pub fn parse(spec: &SettingSpec, input: &Input, current: Option<&Value>) -> Result<Value, String> {
    let _ = (spec, input, current);
    todo!("values::parse")
}

/// A value in the short form [`parse`] takes back.
pub fn text(spec: &SettingSpec, value: &Value) -> String {
    let _ = (spec, value);
    todo!("values::text")
}

#[cfg(test)]
#[path = "values_tests.rs"]
mod tests;
