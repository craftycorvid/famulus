// SPDX-License-Identifier: GPL-3.0-or-later
//! Checks a value against its setting's spec before any driver sees it.

use crate::SettingSpec;
use serde_json::Value;

impl SettingSpec {
    /// The value, normalized (map pairs in key order, colours in lowercase), or
    /// the reason it isn't valid for this setting.
    pub fn validate(&self, value: &Value) -> Result<Value, String> {
        let _ = value;
        todo!("SettingSpec::validate")
    }
}
