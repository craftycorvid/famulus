// SPDX-License-Identifier: GPL-3.0-or-later
//! One device's page, as plain data: its tabs, each setting's row and control,
//! the notes `famulusctl show` gives in words, and the writes in flight.
//!
//! Each row keeps two values. `known` is the last value the daemon reported
//! or accepted; `shown` is what the control shows. They differ only while a
//! write is pending, and only the reply to the latest write puts them together
//! again (spec m2-ui-shell, "Values and writes").

use crate::session::{ReqError, Request};
use famulus_ipc::codes;
use famulus_model::{Group, Kind, Persistence, SettingSpec, Snapshot, text};
use serde_json::Value;
use std::collections::HashMap;

/// What a row shows and edits.
#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// None when there's no value (never written, or unknown).
    Toggle(Option<bool>),
    Choice {
        labels: Vec<String>,
        /// None when the value isn't one of the choices, or there's none.
        index: Option<usize>,
    },
    Range {
        minimum: i64,
        maximum: i64,
        step: i64,
        value: Option<i64>,
        unit: String,
    },
    Text(String),
    Action,
    /// A compound kind's value, read-only until its editor exists
    /// (`m2-ui-editors`), with a swatch for a colour.
    Summary {
        text: String,
        swatch: Option<String>,
    },
}

/// One setting as the window draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: String,
    pub label: String,
    pub description: String,
    pub control: Control,
    pub enabled: bool,
    pub pending: bool,
    pub error: Option<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct RowState {
    known: Value,
    shown: Value,
    /// The seq of the latest write, until its reply.
    pending: Option<u64>,
    error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub device: String,
    /// None until `device.snapshot` answers.
    pub snapshot: Option<Snapshot>,
    /// Why the snapshot couldn't be taken.
    pub failed: Option<String>,
    /// The tab asked for; [`Page::tab`] falls back to the first.
    wanted_tab: Option<Group>,
    rows: HashMap<String, RowState>,
    last_seq: u64,
}

impl Page {
    pub fn new(device: &str, tab: Option<Group>) -> Self {
        Self {
            device: device.into(),
            snapshot: None,
            failed: None,
            wanted_tab: tab,
            rows: HashMap::new(),
            last_seq: 0,
        }
    }

    /// Takes a snapshot's values. A row with a write in flight keeps showing
    /// what was asked for.
    pub fn loaded(&mut self, snapshot: Snapshot) {
        let mut rows = HashMap::new();
        for spec in &snapshot.settings {
            let value = snapshot
                .values
                .get(&spec.id)
                .cloned()
                .unwrap_or(Value::Null);
            let row = match self.rows.remove(&spec.id) {
                Some(mut row) => {
                    if row.pending.is_none() {
                        row.shown = value.clone();
                    }
                    row.known = value;
                    row
                }
                None => RowState {
                    known: value.clone(),
                    shown: value,
                    pending: None,
                    error: None,
                },
            };
            rows.insert(spec.id.clone(), row);
        }
        self.rows = rows;
        self.snapshot = Some(snapshot);
        self.failed = None;
    }

    /// The device's groups, in display order.
    pub fn groups(&self) -> Vec<Group> {
        let settings = self.settings();
        Group::ALL
            .into_iter()
            .filter(|g| settings.iter().any(|s| s.group == *g))
            .collect()
    }

    /// The selected tab: the one asked for if the device has it, or the first.
    pub fn tab(&self) -> Option<Group> {
        let groups = self.groups();
        self.wanted_tab
            .filter(|g| groups.contains(g))
            .or_else(|| groups.first().copied())
    }

    pub fn set_tab(&mut self, group: Group) {
        self.wanted_tab = Some(group);
    }

    /// The tab a setting is on.
    pub fn tab_of(&self, setting: &str) -> Option<Group> {
        self.spec(setting).map(|s| s.group)
    }

    /// The selected tab's rows, in the driver's order.
    pub fn rows(&self, online: bool) -> Vec<Row> {
        let Some(tab) = self.tab() else {
            return Vec::new();
        };
        self.settings()
            .iter()
            .filter(|s| s.group == tab)
            .filter_map(|spec| {
                let state = self.rows.get(&spec.id)?;
                Some(Row {
                    id: spec.id.clone(),
                    label: spec.label.clone(),
                    description: spec.description.clone(),
                    control: control(spec, &state.shown),
                    enabled: online && self.lock(spec).is_none(),
                    pending: state.pending.is_some(),
                    error: state.error.clone(),
                    notes: self.notes(spec, state),
                })
            })
            .collect()
    }

    /// The user changed a control. None when the setting can't take a write
    /// now: there's no snapshot yet, or it's locked.
    pub fn edit(&mut self, setting: &str, value: Value) -> Option<Request> {
        let spec = self.spec(setting)?;
        if self.lock(spec).is_some() {
            return None;
        }
        let row = self.rows.get_mut(setting)?;
        self.last_seq += 1;
        row.shown = value.clone();
        row.pending = Some(self.last_seq);
        Some(Request::Write {
            device: self.device.clone(),
            setting: setting.into(),
            value,
            seq: self.last_seq,
        })
    }

    /// The device reported a value (`setting.changed`, or a fresh read).
    /// The device holds `value` for `setting`, by an event or a read. Returns
    /// reads for the readable settings that this unlocks.
    pub fn changed(&mut self, setting: &str, value: Value) -> Vec<Request> {
        if let Some(row) = self.rows.get_mut(setting)
            && row.pending.is_none()
        {
            row.shown = value.clone();
        }
        self.learn(setting, value)
    }

    /// Takes `value` as what the device holds for `setting`, and returns
    /// reads for the readable settings that this unlocks. famulusd announces
    /// a write before replying to it, so whichever arrives first does this;
    /// the second finds nothing left to unlock.
    fn learn(&mut self, setting: &str, value: Value) -> Vec<Request> {
        let locked_before = self.locked_by(setting);
        let Some(row) = self.rows.get_mut(setting) else {
            return Vec::new();
        };
        row.known = value;
        let locked_after = self.locked_by(setting);
        locked_before
            .into_iter()
            .filter(|id| !locked_after.contains(id))
            .filter(|id| self.spec(id).is_some_and(|s| s.readable))
            .map(|id| Request::Read {
                device: self.device.clone(),
                setting: id,
            })
            .collect()
    }

    pub fn read_done(
        &mut self,
        setting: &str,
        result: Result<Value, ReqError>,
        device_name: &str,
    ) -> Vec<Request> {
        match result {
            Ok(value) => self.changed(setting, value),
            Err(e) => {
                let text = self.error_text(&e, device_name);
                if let Some(row) = self.rows.get_mut(setting)
                    && row.pending.is_none()
                {
                    row.error = Some(text);
                }
                Vec::new()
            }
        }
    }

    /// A write's reply. Returns a read for each readable setting the write
    /// unlocked: the device can change them when its mode changes.
    pub fn write_done(
        &mut self,
        setting: &str,
        seq: u64,
        result: Result<Value, ReqError>,
        device_name: &str,
    ) -> Vec<Request> {
        let error = result
            .as_ref()
            .err()
            .map(|e| self.error_text(e, device_name));
        let Some(row) = self.rows.get_mut(setting) else {
            return Vec::new();
        };
        let latest = row.pending == Some(seq);
        match result {
            Ok(value) => {
                if latest {
                    row.shown = value.clone();
                    row.pending = None;
                    row.error = None;
                }
                self.learn(setting, value)
            }
            Err(_) if latest => {
                row.shown = row.known.clone();
                row.pending = None;
                row.error = error;
                Vec::new()
            }
            // An earlier write's error: the latest write decides.
            Err(_) => Vec::new(),
        }
    }

    /// A failed request in words, by its code (the spec's table).
    pub fn error_text(&self, error: &ReqError, device_name: &str) -> String {
        let e = match error {
            ReqError::Rpc(e) => e,
            ReqError::Lost => return "The connection to famulusd was lost".into(),
            ReqError::Malformed(why) => {
                return format!("famulusd sent something unexpected: {why}");
            }
        };
        let reason = || match &e.data {
            Some(Value::String(why)) => why.clone(),
            _ => e.message.clone(),
        };
        match e.code {
            codes::INVALID_VALUE => format!("Not a valid value: {}", reason()),
            codes::LOCKED => {
                let data = e.data.as_ref();
                let owner = data
                    .and_then(|d| d.get("locked_by"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let held = data.and_then(|d| d.get("value")).unwrap_or(&Value::Null);
                match self.spec(owner) {
                    Some(spec) => format!("Locked by {} ({})", spec.label, text::value(spec, held)),
                    None => format!("Locked by {owner} ({})", text::plain(held)),
                }
            }
            codes::OFFLINE => format!("{device_name} is offline"),
            codes::DEVICE_ERROR => format!("The device refused it: {}", reason()),
            codes::TIMEOUT => "The device didn't answer within 10 s".into(),
            _ => e.message.clone(),
        }
    }

    fn settings(&self) -> &[SettingSpec] {
        self.snapshot
            .as_ref()
            .map_or(&[], |s| s.settings.as_slice())
    }

    pub fn spec(&self, id: &str) -> Option<&SettingSpec> {
        self.settings().iter().find(|s| s.id == id)
    }

    fn known(&self, id: &str) -> &Value {
        self.rows.get(id).map_or(&Value::Null, |row| &row.known)
    }

    /// What locks `spec`, if anything does: the same rule as `famulusctl`,
    /// a `locked_by` setting holding a value outside `unlocked_values`.
    fn lock(&self, spec: &SettingSpec) -> Option<(&SettingSpec, &Value)> {
        let owner = self.spec(spec.locked_by.as_deref()?)?;
        let held = self.known(&owner.id);
        (!spec.unlocked_values.contains(held)).then_some((owner, held))
    }

    /// The settings `owner` locks right now, in the driver's order.
    fn locked_by(&self, owner: &str) -> Vec<String> {
        self.settings()
            .iter()
            .filter(|s| s.locked_by.as_deref() == Some(owner) && self.lock(s).is_some())
            .map(|s| s.id.clone())
            .collect()
    }

    fn notes(&self, spec: &SettingSpec, state: &RowState) -> Vec<String> {
        let mut notes = Vec::new();
        if let Some((owner, held)) = self.lock(spec) {
            let mut note = format!(
                "Locked by {} while it's {}",
                owner.label,
                text::value(owner, held)
            );
            if owner.group != spec.group {
                note += &format!(" (on the {} tab)", owner.group.label());
            }
            notes.push(note);
        }
        if spec.kind == Kind::Action {
            return notes;
        }
        if !spec.readable {
            if state.known.is_null() {
                notes.push("Not set by Famulus".into());
                if let Some(default) = &spec.default {
                    notes.push(format!("Device default: {}", with_unit(spec, default)));
                }
            } else {
                notes.push(
                    "This device can't report this setting; this is the last value Famulus wrote."
                        .into(),
                );
            }
        }
        match spec.persistence {
            Persistence::Host => {
                notes.push("Famulus sets this again whenever the device reconnects.".into())
            }
            Persistence::Volatile => {
                notes.push("The device forgets this when it's switched off.".into())
            }
            Persistence::Flash => {}
        }
        notes
    }
}

fn control(spec: &SettingSpec, value: &Value) -> Control {
    match spec.kind {
        Kind::Toggle => Control::Toggle(value.as_bool()),
        Kind::Choice => Control::Choice {
            labels: spec.choices.iter().map(|c| c.1.clone()).collect(),
            index: spec.choices.iter().position(|c| c.0 == *value),
        },
        Kind::Range => Control::Range {
            minimum: spec.minimum,
            maximum: spec.maximum,
            step: spec.step,
            value: value.as_i64(),
            unit: spec.unit.clone(),
        },
        Kind::Text => Control::Text(value.as_str().unwrap_or_default().into()),
        Kind::Action => Control::Action,
        Kind::MultiRange
        | Kind::ChoiceMap
        | Kind::DpiPresets
        | Kind::Color
        | Kind::Gradient
        | Kind::Effect => Control::Summary {
            text: summary(spec, value),
            swatch: (spec.kind == Kind::Color)
                .then(|| value.as_str().map(String::from))
                .flatten(),
        },
    }
}

/// A compound value in the short form `famulusctl show` prints, with words
/// for a value that isn't there.
fn summary(spec: &SettingSpec, value: &Value) -> String {
    match value {
        Value::Null if spec.kind == Kind::Color && spec.allow_off && spec.readable => "off".into(),
        Value::Null if !spec.readable => "Not set".into(),
        Value::Null => "Unknown".into(),
        value => text::value(spec, value),
    }
}

/// A value in its short form, with a range's unit.
fn with_unit(spec: &SettingSpec, value: &Value) -> String {
    let text = text::value(spec, value);
    match spec.kind {
        Kind::Range => text + &spec.unit,
        _ => text,
    }
}
