// SPDX-License-Identifier: GPL-3.0-or-later
//! How famulusctl prints things.

use crate::values;
use famulus_ipc::Event;
use famulus_model::{
    Battery, Choice, DeviceKind, DeviceStatus, EffectSpec, Group, Kind, ParamKind, SettingSpec,
    Snapshot,
};
use serde_json::Value;

/// The `list` table: id, kind, online state, battery and name.
pub fn table(devices: &[DeviceStatus]) -> String {
    if devices.is_empty() {
        return "No devices.\n".into();
    }
    let rows: Vec<[String; 5]> = devices
        .iter()
        .map(|d| {
            let mut name = d.info.name.clone();
            if let Some(via) = &d.info.via {
                name += &format!(" (via {via})");
            }
            [
                d.info.id.clone(),
                kind(d.info.kind).into(),
                if d.online { "online" } else { "offline" }.into(),
                battery(d.battery.as_ref()),
                name,
            ]
        })
        .collect();
    let header = ["ID", "KIND", "STATE", "BATTERY", "NAME"].map(String::from);
    let mut widths = header.clone().map(|h| h.len());
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let mut out = String::new();
    for row in std::iter::once(&header).chain(&rows) {
        let mut line = String::new();
        for (i, (cell, width)) in row.iter().zip(widths).enumerate() {
            if i + 1 == row.len() {
                line += cell;
            } else {
                line += &format!("{cell:width$}  ");
            }
        }
        out += line.trim_end();
        out.push('\n');
    }
    out
}

/// One `watch` line per event.
pub fn event_line(event: &Event) -> String {
    match event {
        Event::DeviceAdded(d) => format!("added    {}  {}", d.info.id, d.info.name),
        Event::DeviceRemoved { device } => format!("removed  {device}"),
        Event::DeviceOnline { device, online } => {
            format!("{:8} {device}", if *online { "online" } else { "offline" })
        }
        Event::BatteryChanged { device, battery: b } => {
            format!("battery  {device}  {}", battery(b.as_ref()))
        }
        Event::SettingChanged {
            device,
            setting,
            value,
        } => format!("setting  {device}  {setting} = {value}"),
    }
}

pub fn kind(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Mouse => "mouse",
        DeviceKind::Keyboard => "keyboard",
        DeviceKind::Headset => "headset",
        DeviceKind::Receiver => "receiver",
        DeviceKind::Other => "other",
    }
}

/// A battery, or `-` when it's unknown.
pub fn battery(battery: Option<&Battery>) -> String {
    battery.map_or_else(|| "-".into(), Battery::summary)
}

/// `show`: the device, then its settings by group, each with its value,
/// what it accepts and any notes.
pub fn show(snapshot: &Snapshot) -> String {
    let status = &snapshot.status;
    let mut out = format!("{}  {}\n", status.info.name, status.info.id);
    let mut state = vec![
        kind(status.info.kind).to_string(),
        if status.online { "online" } else { "offline" }.into(),
    ];
    if let Some(battery) = &status.battery {
        state.push(format!("battery {}", battery.summary()));
    }
    if let Some(via) = &status.info.via {
        state.push(format!("via {via}"));
    }
    out += &state.join(", ");
    out.push('\n');
    for (label, value) in &snapshot.details {
        out += &format!("{label}: {value}\n");
    }
    for group in GROUPS {
        let settings: Vec<&SettingSpec> = snapshot
            .settings
            .iter()
            .filter(|s| s.group == group)
            .collect();
        if settings.is_empty() {
            continue;
        }
        out += &format!("\n{}\n", group_name(group));
        for spec in settings {
            let value = snapshot.values.get(&spec.id).unwrap_or(&Value::Null);
            out += &format!("  {} ({}): {}\n", spec.label, spec.id, shown(spec, value));
            out += &format!("      accepts {}\n", accepts(spec));
            if let Some(default) = &spec.default {
                out += &format!("      default {}\n", default_text(spec, default));
            }
            for note in notes(spec, snapshot) {
                out += &format!("      {note}\n");
            }
            if !spec.description.is_empty() {
                out += &format!("      {}\n", spec.description);
            }
        }
    }
    out
}

/// Groups in the order `show` prints them.
const GROUPS: [Group; 6] = [
    Group::Performance,
    Group::Audio,
    Group::Lighting,
    Group::Power,
    Group::Input,
    Group::Other,
];

fn group_name(group: Group) -> &'static str {
    match group {
        Group::Performance => "Performance",
        Group::Audio => "Audio",
        Group::Lighting => "Lighting",
        Group::Power => "Power",
        Group::Input => "Buttons & Scrolling",
        Group::Other => "Other",
    }
}

/// A value for reading: the short form, a range's unit, and words for a
/// value that isn't there.
fn shown(spec: &SettingSpec, value: &Value) -> String {
    match (spec.kind, value) {
        (Kind::Action, _) => "an action".into(),
        (Kind::Color, Value::Null) if spec.allow_off && !spec.readable => {
            "off, or never written".into()
        }
        (Kind::Color, Value::Null) if spec.allow_off => "off".into(),
        (_, Value::Null) if !spec.readable => "never written".into(),
        (_, Value::Null) => "unknown".into(),
        (Kind::Range, value) => format!("{}{}", values::text(spec, value), spec.unit),
        (_, value) => values::text(spec, value),
    }
}

/// A default in the form `set` takes, with a range's unit.
fn default_text(spec: &SettingSpec, default: &Value) -> String {
    let text = values::text(spec, default);
    match spec.kind {
        Kind::Range => text + &spec.unit,
        _ => text,
    }
}

/// What a setting accepts, in the forms `set` takes.
pub fn accepts(spec: &SettingSpec) -> String {
    match spec.kind {
        Kind::Toggle => "on or off".into(),
        Kind::Choice => format!("one of {}", choices(&spec.choices)),
        Kind::Range => range(spec),
        Kind::MultiRange => format!("key=value for {}; each {}", keys(spec), range(spec)),
        Kind::ChoiceMap => {
            let per_key: Vec<(&Value, &[Choice])> = spec
                .keys
                .iter()
                .map(|(key, _)| (key, values::choices_for(spec, key)))
                .collect();
            let first = per_key.first().map_or(&[][..], |(_, c)| *c);
            let each = if per_key.iter().all(|(_, c)| *c == first) {
                format!("each one of {}", choices(first))
            } else {
                per_key
                    .iter()
                    .map(|(key, c)| format!("{} one of {}", values::plain(key), choices(c)))
                    .collect::<Vec<_>>()
                    .join("; ")
            };
            format!("key=value for {}; {each}", keys(spec))
        }
        Kind::DpiPresets => format!(
            "1 to {} comma-separated values, each {}",
            spec.max_items,
            range(spec)
        ),
        Kind::Color if spec.allow_off => "#rrggbb, or off".into(),
        Kind::Color => "#rrggbb".into(),
        Kind::Action => "no value: setting it runs it".into(),
        Kind::Text => "any text".into(),
        Kind::Gradient => format!(
            "#rrggbb, or <ms>ms <position>%:#rrggbb,… with 1 to {} stops, over {} to {} ms",
            spec.max_items, spec.minimum, spec.maximum
        ),
        Kind::Effect => {
            let mut text = "<effect> <parameter>=<value>,…, the effect one of:".to_string();
            for effect in &spec.effects {
                text += &format!("\n        {}: {}", effect.label, params(effect));
            }
            text
        }
    }
}

/// An effect's parameters, each with what it takes and its default.
fn params(effect: &EffectSpec) -> String {
    if effect.params.is_empty() {
        return "no parameters".into();
    }
    effect
        .params
        .iter()
        .map(|p| {
            let mut text = match p.kind {
                ParamKind::Color => format!("{} #rrggbb", p.key),
                ParamKind::Range => format!("{} {} to {}", p.key, p.minimum, p.maximum),
                ParamKind::Choice => {
                    let labels: Vec<&str> = p.choices.iter().map(|c| c.1.as_str()).collect();
                    format!("{} one of {}", p.key, labels.join(", "))
                }
            };
            if let Some(default) = &p.default {
                let default = match p.kind {
                    ParamKind::Choice => p
                        .choices
                        .iter()
                        .find(|c| c.0 == *default)
                        .map_or_else(|| values::plain(default), |c| c.1.clone()),
                    _ => values::plain(default),
                };
                text += &format!(", default {default}");
            }
            text
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn range(spec: &SettingSpec) -> String {
    let mut text = format!("{} to {}{}", spec.minimum, spec.maximum, spec.unit);
    if spec.step > 1 {
        text += &format!(", in steps of {}", spec.step);
    }
    text
}

fn keys(spec: &SettingSpec) -> String {
    let keys: Vec<String> = spec
        .keys
        .iter()
        .map(|(key, label)| {
            let key = values::plain(key);
            if *label == key {
                key
            } else {
                format!("{key} ({label})")
            }
        })
        .collect();
    format!("keys {}", keys.join(", "))
}

/// Choices as `set` takes them: the label when it starts with the value,
/// otherwise both. A long list is cut short.
fn choices(choices: &[Choice]) -> String {
    let items: Vec<String> = choices
        .iter()
        .map(|Choice(value, label)| {
            let value = values::plain(value);
            if label.starts_with(&value) {
                label.clone()
            } else {
                format!("{value} ({label})")
            }
        })
        .collect();
    if items.len() <= 10 {
        return items.join(", ");
    }
    format!(
        "{}, …, {} ({} choices)",
        items[..3].join(", "),
        items[items.len() - 1],
        items.len()
    )
}

fn notes(spec: &SettingSpec, snapshot: &Snapshot) -> Vec<String> {
    let mut notes = Vec::new();
    if !spec.readable && spec.kind != Kind::Action {
        notes.push("write-only: last written".into());
    }
    if let Some(owner) = &spec.locked_by
        && let Some(held) = snapshot.values.get(owner)
        && !spec.unlocked_values.contains(held)
    {
        let held = snapshot
            .settings
            .iter()
            .find(|s| &s.id == owner)
            .map_or_else(|| values::plain(held), |s| values::text(s, held));
        notes.push(format!("locked by {owner} ({held})"));
    }
    notes
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
