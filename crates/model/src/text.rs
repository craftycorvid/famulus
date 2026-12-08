// SPDX-License-Identifier: GPL-3.0-or-later
//! A value as people read it: each kind's short form, which `famulusctl`
//! prints and parses back, and which the window shows for values it can't
//! edit. Moved here from `famulusctl` so the two say the same thing.

use crate::{Choice, EffectSpec, Kind, ParamKind, SettingSpec};
use serde_json::{Map, Value};

/// A value in its short form. `none` stands for a value that isn't there,
/// unless it means off. A range's unit is left to the caller.
pub fn value(spec: &SettingSpec, value: &Value) -> String {
    match (spec.kind, value) {
        (Kind::Color, Value::Null) if spec.allow_off => "off".into(),
        (_, Value::Null) => "none".into(),
        (Kind::Toggle, Value::Bool(on)) => if *on { "on" } else { "off" }.into(),
        (Kind::Choice, value) => choice_text(&spec.choices, value),
        (Kind::MultiRange, Value::Array(pairs)) => pairs
            .iter()
            .filter_map(|pair| match pair.as_array().map(Vec::as_slice) {
                Some([key, item]) => Some(format!("{}={}", plain(key), plain(item))),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(","),
        (Kind::ChoiceMap, Value::Array(pairs)) => pairs
            .iter()
            .filter_map(|pair| match pair.as_array().map(Vec::as_slice) {
                Some([key, item]) => Some(format!("{}={}", plain(key), item_text(spec, key, item))),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(","),
        (Kind::Effect, Value::Object(object)) => effect_text(spec, object),
        (Kind::DpiPresets, Value::Array(items)) => {
            items.iter().map(plain).collect::<Vec<_>>().join(",")
        }
        (Kind::Gradient, Value::Object(gradient)) => {
            let stops: Vec<String> = gradient
                .get("stops")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|stop| match stop.as_array().map(Vec::as_slice) {
                    Some([position, color]) => {
                        Some(format!("{}%:{}", plain(position), plain(color)))
                    }
                    _ => None,
                })
                .collect();
            let duration = gradient.get("duration").map(plain).unwrap_or_default();
            format!("{duration}ms {}", stops.join(","))
        }
        (_, value) => plain(value),
    }
}

/// A choice map's item: a name as it is, and a number or true/false, which
/// mean nothing on their own, as its label.
fn item_text(spec: &SettingSpec, key: &Value, item: &Value) -> String {
    if item.is_string() {
        plain(item)
    } else {
        choice_text(choices_for(spec, key), item)
    }
}

/// `<effect> <parameter>=<value>,…`, the effect by its label unless that
/// would read back as another effect, and choices by their labels.
fn effect_text(spec: &SettingSpec, object: &Map<String, Value>) -> String {
    let id = object.get("effect").unwrap_or(&Value::Null);
    let Some(effect) = spec.effects.iter().find(|e| e.value == *id) else {
        return Value::Object(object.clone()).to_string();
    };
    let name = if find_effect(spec, &effect.label).map(|e| &e.value) == Some(id) {
        effect.label.clone()
    } else {
        plain(id)
    };
    let params: Vec<String> = effect
        .params
        .iter()
        .filter_map(|p| {
            let value = object.get(&p.key)?;
            let text = match p.kind {
                ParamKind::Choice => choice_text(&p.choices, value),
                ParamKind::Color | ParamKind::Range => plain(value),
            };
            Some(format!("{}={text}", p.key))
        })
        .collect();
    if params.is_empty() {
        name
    } else {
        format!("{name} {}", params.join(","))
    }
}

/// A choice map key's choices: its own, or else the ones its keys share.
pub fn choices_for<'a>(spec: &'a SettingSpec, key: &Value) -> &'a [Choice] {
    spec.key_choices
        .iter()
        .find(|(k, _)| k == key)
        .map_or(spec.choices.as_slice(), |(_, choices)| choices.as_slice())
}

/// A key or value as people type it: strings without their quotes.
pub fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        value => value.to_string(),
    }
}

/// The choice whose value reads as `text`, or else the one labelled `text`
/// in any case.
pub fn find_choice<'a>(choices: &'a [Choice], text: &str) -> Option<&'a Value> {
    let lower = text.to_lowercase();
    choices
        .iter()
        .find(|c| plain(&c.0) == text)
        .or_else(|| choices.iter().find(|c| c.1.to_lowercase() == lower))
        .map(|c| &c.0)
}

/// The effect whose value reads as `text`, or else the one labelled `text` in
/// any case.
pub fn find_effect<'a>(spec: &'a SettingSpec, text: &str) -> Option<&'a EffectSpec> {
    let lower = text.to_lowercase();
    spec.effects
        .iter()
        .find(|e| plain(&e.value) == text)
        .or_else(|| {
            spec.effects
                .iter()
                .find(|e| e.label.to_lowercase() == lower)
        })
}

/// A choice's label, unless the label would read back as another choice.
fn choice_text(choices: &[Choice], value: &Value) -> String {
    match choices.iter().find(|c| c.0 == *value) {
        Some(choice) if find_choice(choices, &choice.1) == Some(value) => choice.1.clone(),
        _ => plain(value),
    }
}
