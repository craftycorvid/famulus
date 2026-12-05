// SPDX-License-Identifier: GPL-3.0-or-later
//! Famulus's vendor-neutral model.
//!
//! The setting types mirror the Python prototype (`prototype/famulus/model.py`)
//! and serialize to exactly the JSON its `wire.py` produces, so the two can be
//! compared directly. Setting values are arbitrary JSON: each driver decides
//! what its values look like.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How a setting is edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// `bool`.
    Toggle,
    /// One of `choices`.
    Choice,
    /// An integer in `minimum..=maximum` by `step`.
    Range,
    /// `{key: int}`, such as EQ bands; all keys share `minimum` and `maximum`.
    MultiRange,
    /// `{key: choice}`, such as DPI X / Y / lift-off distance.
    ChoiceMap,
    /// A list of 1..=`max_items` DPI stages.
    DpiPresets,
    /// `"#rrggbb"`, or null for off when `allow_off`.
    Color,
    /// A fire-and-forget button with no value.
    Action,
    /// Free-form text, the escape hatch for exotic settings.
    Text,
}

/// UI sections, in display order. Serialized by name (`"PERFORMANCE"`), as the prototype does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Group {
    Performance,
    Audio,
    Lighting,
    Power,
    /// "Buttons & Scrolling".
    Input,
    Other,
}

/// One option of a choice: the opaque value the driver understands, and its label.
/// Serialized as `[value, label]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Choice(pub Value, pub String);

/// The description of one setting, enough for a UI to render and edit it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingSpec {
    pub id: String,
    pub label: String,
    pub kind: Kind,
    pub group: Group,
    pub description: String,
    /// `Choice` options.
    pub choices: Vec<Choice>,
    /// `Range`, `MultiRange` and `DpiPresets` bounds.
    pub minimum: i64,
    pub maximum: i64,
    pub step: i64,
    pub unit: String,
    /// `MultiRange` / `ChoiceMap` keys, in order, as `[key, label]`.
    pub keys: Vec<(Value, String)>,
    /// `ChoiceMap` options per key, as `[key, [[value, label], …]]`.
    pub key_choices: Vec<(Value, Vec<Choice>)>,
    /// `DpiPresets`: the most stages the device holds.
    pub max_items: i64,
    /// `Color`: whether null (off) is allowed.
    pub allow_off: bool,
    /// False when the hardware can't report the value back, so the UI shows the last value written.
    pub readable: bool,
    /// Another setting that overrides this one while it holds a value outside `unlocked_values`.
    pub locked_by: Option<String>,
    pub unlocked_values: Vec<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BatteryState {
    Unknown,
    Discharging,
    Charging,
    Full,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Battery {
    /// Percent, when the device reports one.
    pub level: Option<u8>,
    pub state: BatteryState,
    pub voltage_mv: Option<u32>,
}

/// One HID interface of a supported device, as the daemon reports it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HidInterface {
    /// Stable while the device stays plugged in: `vvvv:pppp:<interface>`, plus a
    /// short path hash when two interfaces would otherwise collide.
    pub id: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub interface_number: i32,
    pub usage_page: u16,
    pub usage: u16,
    pub manufacturer: String,
    pub product: String,
}
