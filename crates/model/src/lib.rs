// SPDX-License-Identifier: GPL-3.0-or-later
//! Famulus's vendor-neutral model.
//!
//! The setting types mirror the Python prototype (`prototype/famulus/model.py`)
//! and serialize to exactly the JSON its `wire.py` produces, so the two can be
//! compared directly. Setting values are arbitrary JSON: each driver decides
//! what its values look like.

pub mod text;
mod validate;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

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
    /// `[[key, int], …]`, such as EQ bands; all keys share `minimum`, `maximum` and `step`.
    MultiRange,
    /// `[[key, choice value], …]`, such as DPI X / Y / lift-off distance.
    ChoiceMap,
    /// A list of 1..=`max_items` DPI stages.
    DpiPresets,
    /// `"#rrggbb"`, or null for off when `allow_off`.
    Color,
    /// A fire-and-forget button with no value.
    Action,
    /// Free-form text, the escape hatch for exotic settings.
    Text,
    /// A steady `"#rrggbb"`, or `{"duration": ms, "stops": [[position, "#rrggbb"], …]}`:
    /// the duration within `minimum..=maximum`, 1..=`max_items` stops at positions 0–100.
    Gradient,
    /// One of `effects` and exactly the parameters it takes:
    /// `{"effect": <its value>, "<parameter>": <value>, …}`, such as a lighting zone's.
    Effect,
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

impl Group {
    /// Every group, in display order.
    pub const ALL: [Group; 6] = [
        Group::Performance,
        Group::Audio,
        Group::Lighting,
        Group::Power,
        Group::Input,
        Group::Other,
    ];

    /// The name people see: `famulusctl show`'s headings and the window's tabs.
    pub fn label(self) -> &'static str {
        match self {
            Group::Performance => "Performance",
            Group::Audio => "Audio",
            Group::Lighting => "Lighting",
            Group::Power => "Power",
            Group::Input => "Buttons & Scrolling",
            Group::Other => "Other",
        }
    }
}

/// One option of a choice: the opaque value the driver understands, and its label.
/// Serialized as `[value, label]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Choice(pub Value, pub String);

/// One effect an `Effect` setting can show, and the parameters it takes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectSpec {
    /// What the driver understands, such as the device's own effect number.
    pub value: Value,
    pub label: String,
    #[serde(default)]
    pub params: Vec<ParamSpec>,
}

/// One parameter of an effect, such as its colour or period.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamSpec {
    /// Its key in the effect's value.
    pub key: String,
    pub label: String,
    pub kind: ParamKind,
    /// A `Range` parameter's bounds.
    #[serde(default)]
    pub minimum: i64,
    #[serde(default)]
    pub maximum: i64,
    /// A `Choice` parameter's options.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
    /// What famulusctl uses when it's left out and the effect changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
}

/// What an effect parameter takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamKind {
    /// `"#rrggbb"`.
    Color,
    /// An integer in `minimum..=maximum`.
    Range,
    /// One of `choices`.
    Choice,
}

impl ParamSpec {
    pub fn color(key: &str, label: &str) -> Self {
        Self::new(key, label, ParamKind::Color)
    }

    pub fn range(key: &str, label: &str, minimum: i64, maximum: i64) -> Self {
        Self {
            minimum,
            maximum,
            ..Self::new(key, label, ParamKind::Range)
        }
    }

    pub fn choice(key: &str, label: &str, choices: Vec<Choice>) -> Self {
        Self {
            choices,
            ..Self::new(key, label, ParamKind::Choice)
        }
    }

    pub fn default_value(mut self, value: Value) -> Self {
        self.default = Some(value);
        self
    }

    fn new(key: &str, label: &str, kind: ParamKind) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            kind,
            minimum: 0,
            maximum: 0,
            choices: Vec::new(),
            default: None,
        }
    }
}

/// What happens to a value once the device accepts it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Persistence {
    /// Nothing more: the value lasts until the device forgets it.
    #[default]
    Volatile,
    /// Nothing more: the device keeps it in its own memory.
    Flash,
    /// The daemon stores it and re-applies it whenever the device comes online.
    Host,
}

impl Persistence {
    pub fn is_volatile(&self) -> bool {
        *self == Persistence::Volatile
    }
}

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
    /// `ChoiceMap` options per key, as `[key, [[value, label], …]]`. A key
    /// with no entry here takes `choices`, so a long shared list is sent once.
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
    /// Left out of the JSON when `Volatile`, so the prototype's specs round-trip unchanged.
    #[serde(default, skip_serializing_if = "Persistence::is_volatile")]
    pub persistence: Persistence,
    /// What the setting means, for quick controls and profiles: `dpi`, `polling_rate`,
    /// `onboard_profiles`, `sidetone`, `equalizer`, `sleep_timer` or `lighting`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// What the device starts with, where its definition says. Never shown as the
    /// current value; famulusctl merges a map's missing keys from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// `Effect`: the effects to choose from, each with its parameters. Left out
    /// of the JSON when empty, so the prototype's specs round-trip unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectSpec>,
}

impl SettingSpec {
    /// A setting with the prototype's defaults: a 0..=100 range by 1, one item,
    /// readable, unlocked and volatile. The builder methods below fill in the rest.
    pub fn new(id: &str, label: &str, kind: Kind, group: Group) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind,
            group,
            description: String::new(),
            choices: Vec::new(),
            minimum: 0,
            maximum: 100,
            step: 1,
            unit: String::new(),
            keys: Vec::new(),
            key_choices: Vec::new(),
            max_items: 1,
            allow_off: false,
            readable: true,
            locked_by: None,
            unlocked_values: Vec::new(),
            persistence: Persistence::Volatile,
            role: None,
            default: None,
            effects: Vec::new(),
        }
    }

    pub fn description(mut self, text: &str) -> Self {
        self.description = text.into();
        self
    }

    pub fn choices(mut self, choices: Vec<Choice>) -> Self {
        self.choices = choices;
        self
    }

    pub fn range(mut self, minimum: i64, maximum: i64, step: i64) -> Self {
        (self.minimum, self.maximum, self.step) = (minimum, maximum, step);
        self
    }

    pub fn unit(mut self, unit: &str) -> Self {
        self.unit = unit.into();
        self
    }

    pub fn keys(mut self, keys: Vec<(Value, String)>) -> Self {
        self.keys = keys;
        self
    }

    pub fn key_choices(mut self, key_choices: Vec<(Value, Vec<Choice>)>) -> Self {
        self.key_choices = key_choices;
        self
    }

    pub fn max_items(mut self, max_items: i64) -> Self {
        self.max_items = max_items;
        self
    }

    pub fn allow_off(mut self) -> Self {
        self.allow_off = true;
        self
    }

    pub fn write_only(mut self) -> Self {
        self.readable = false;
        self
    }

    pub fn locked_by(mut self, owner: &str, unlocked_values: Vec<Value>) -> Self {
        self.locked_by = Some(owner.into());
        self.unlocked_values = unlocked_values;
        self
    }

    pub fn persistence(mut self, persistence: Persistence) -> Self {
        self.persistence = persistence;
        self
    }

    pub fn role(mut self, role: &str) -> Self {
        self.role = Some(role.into());
        self
    }

    pub fn default_value(mut self, value: Value) -> Self {
        self.default = Some(value);
        self
    }

    pub fn effects(mut self, effects: Vec<EffectSpec>) -> Self {
        self.effects = effects;
        self
    }

    /// The label of `value` among `choices`, if it is one.
    pub fn choice_label(&self, value: &Value) -> Option<&str> {
        self.choices
            .iter()
            .find(|c| c.0 == *value)
            .map(|c| c.1.as_str())
    }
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

impl Battery {
    /// A short description for lists: `73%`, `73% charging`, `100% full`,
    /// or the state or voltage when there's no percentage.
    pub fn summary(&self) -> String {
        let state = match self.state {
            BatteryState::Charging => "charging",
            BatteryState::Full => "full",
            BatteryState::Discharging | BatteryState::Unknown => "",
        };
        match (self.level, self.voltage_mv) {
            (Some(level), _) if state.is_empty() => format!("{level}%"),
            (Some(level), _) => format!("{level}% {state}"),
            (None, _) if !state.is_empty() => state.into(),
            (None, Some(mv)) => format!("{mv} mV"),
            (None, None) => "unknown".into(),
        }
    }
}

/// How a device with more than one connects: by cable, or through its 2.4 GHz
/// dongle. One device can have both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Connection {
    #[serde(rename = "wired")]
    Wired,
    #[serde(rename = "2.4 GHz")]
    Wireless,
}

impl Connection {
    /// `wired` or `2.4 GHz`, as people say it and as JSON spells it.
    pub fn label(self) -> &'static str {
        match self {
            Connection::Wired => "wired",
            Connection::Wireless => "2.4 GHz",
        }
    }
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

/// What kind of device this is, as a user sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Mouse,
    Keyboard,
    Headset,
    Receiver,
    Other,
}

/// How far support for a device has been checked (DESIGN section 10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportLevel {
    /// Tested by the maintainers on the hardware.
    Verified,
    /// Reported working by someone with the hardware.
    Reported,
    /// Expected to work, never tried.
    Untested,
}

/// One device as a user thinks of it: a mouse, a headset, a receiver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// `<driver>:<key>`, plus `#2`, `#3`… for a second identical device.
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub driver: String,
    pub support: SupportLevel,
    /// The id of the receiver this device is connected through, if any.
    pub via: Option<String>,
}

/// A device and its state: one item of `devices.list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceStatus {
    #[serde(flatten)]
    pub info: DeviceInfo,
    pub online: bool,
    /// Unknown (null) while the device is offline or doesn't report it.
    pub battery: Option<Battery>,
}

/// Everything about one device: the result of `device.snapshot`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(flatten)]
    pub status: DeviceStatus,
    /// Label/value pairs such as serial number, firmware and protocol, in display order.
    pub details: Vec<(String, String)>,
    pub settings: Vec<SettingSpec>,
    /// Current values by setting id. A write-only setting has its last-written value,
    /// or null if it was never written.
    pub values: Map<String, Value>,
}
