// SPDX-License-Identifier: GPL-3.0-or-later
//! Setting values on the command line: each kind's short form, `--json`, and
//! the same short form back for printing.

use famulus_model::{Choice, Kind, SettingSpec};
use serde_json::{Value, json};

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
    let value = match (input, spec.kind) {
        (Input::Json(text), _) => {
            serde_json::from_str(text).map_err(|e| format!("that isn't JSON: {e}"))?
        }
        (Input::Nothing, Kind::Action) => Value::Null,
        (Input::Nothing, _) => return Err(format!("{} needs a value", spec.id)),
        (Input::Text(_), Kind::Action) => {
            return Err(format!("{} is an action: it takes no value", spec.id));
        }
        (Input::Text(text), Kind::Text) => Value::String(text.clone()),
        (Input::Text(text), _) => short(spec, text.trim(), current)?,
    };
    spec.validate(&value)
}

/// A value in the short form [`parse`] takes back. `none` stands for a
/// value that isn't there, unless it means off.
pub fn text(spec: &SettingSpec, value: &Value) -> String {
    match (spec.kind, value) {
        (Kind::Color, Value::Null) if spec.allow_off => "off".into(),
        (_, Value::Null) => "none".into(),
        (Kind::Toggle, Value::Bool(on)) => if *on { "on" } else { "off" }.into(),
        (Kind::Choice, value) => choice_text(&spec.choices, value),
        (Kind::MultiRange | Kind::ChoiceMap, Value::Array(pairs)) => pairs
            .iter()
            .filter_map(|pair| match pair.as_array().map(Vec::as_slice) {
                Some([key, item]) => Some(format!("{}={}", plain(key), plain(item))),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(","),
        (Kind::DpiPresets, Value::Array(items)) => {
            items.iter().map(plain).collect::<Vec<_>>().join(",")
        }
        (_, value) => plain(value),
    }
}

/// A key or value as the user types it: strings without their quotes.
pub fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        value => value.to_string(),
    }
}

/// The choice whose value reads as `text`, or else the one labelled `text`
/// in any case.
fn find_choice<'a>(choices: &'a [Choice], text: &str) -> Option<&'a Value> {
    let lower = text.to_lowercase();
    choices
        .iter()
        .find(|c| plain(&c.0) == text)
        .or_else(|| choices.iter().find(|c| c.1.to_lowercase() == lower))
        .map(|c| &c.0)
}

/// A choice's label, unless the label would read back as another choice.
fn choice_text(choices: &[Choice], value: &Value) -> String {
    match choices.iter().find(|c| c.0 == *value) {
        Some(choice) if find_choice(choices, &choice.1) == Some(value) => choice.1.clone(),
        _ => plain(value),
    }
}

fn short(spec: &SettingSpec, text: &str, current: Option<&Value>) -> Result<Value, String> {
    match spec.kind {
        Kind::Toggle => match text.to_lowercase().as_str() {
            "on" | "true" | "1" => Ok(json!(true)),
            "off" | "false" | "0" => Ok(json!(false)),
            _ => Err(format!("expected on or off, not {text:?}")),
        },
        Kind::Choice => find_choice(&spec.choices, text).cloned().ok_or_else(|| {
            let labels: Vec<&str> = spec.choices.iter().map(|c| c.1.as_str()).collect();
            format!("{text:?} isn't one of {}", labels.join(", "))
        }),
        Kind::Range => integer(text),
        Kind::MultiRange | Kind::ChoiceMap => map(spec, text, current),
        Kind::DpiPresets => text
            .split(',')
            .map(|item| integer(item.trim()))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        Kind::Color if text.eq_ignore_ascii_case("off") => Ok(Value::Null),
        Kind::Color | Kind::Text => Ok(Value::String(text.into())),
        Kind::Action => unreachable!("an action has no short form"),
        Kind::Gradient => todo!("the gradient short form (step 10)"),
    }
}

fn integer(text: &str) -> Result<Value, String> {
    text.parse::<i64>()
        .map(Value::from)
        .map_err(|_| format!("{text:?} isn't a whole number"))
}

/// `key=value,...`, merged into the current value.
fn map(spec: &SettingSpec, text: &str, current: Option<&Value>) -> Result<Value, String> {
    let mut items: Vec<(&Value, Option<Value>)> =
        spec.keys.iter().map(|(key, _)| (key, None)).collect();
    if let Some(Value::Array(pairs)) = current {
        for pair in pairs {
            if let Some([key, item]) = pair.as_array().map(Vec::as_slice)
                && let Some(slot) = items.iter_mut().find(|(k, _)| *k == key)
            {
                slot.1 = Some(item.clone());
            }
        }
    }
    let mut given = Vec::new();
    for part in text.split(',') {
        let (key, item) = part
            .split_once('=')
            .ok_or_else(|| format!("expected key=value, not {part:?}"))?;
        let (key, item) = (key.trim(), item.trim());
        let index = find_key(spec, key).ok_or_else(|| {
            let keys: Vec<String> = spec.keys.iter().map(|(k, _)| plain(k)).collect();
            format!("no key {key:?}; the keys are {}", keys.join(", "))
        })?;
        if given.contains(&index) {
            return Err(format!("{key} is given twice"));
        }
        given.push(index);
        let value = match spec.kind {
            Kind::MultiRange => integer(item)?,
            _ => {
                let choices = spec
                    .key_choices
                    .iter()
                    .find(|(k, _)| k == items[index].0)
                    .map_or(&[][..], |(_, choices)| choices.as_slice());
                find_choice(choices, item)
                    .cloned()
                    .ok_or_else(|| format!("{item:?} isn't one of the choices for {key}"))?
            }
        };
        items[index].1 = Some(value);
    }
    let missing: Vec<String> = items
        .iter()
        .filter(|(_, item)| item.is_none())
        .map(|(key, _)| plain(key))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "there's no current value for {}, so give every key",
            missing.join(", ")
        ));
    }
    Ok(Value::Array(
        items
            .into_iter()
            .map(|(key, item)| json!([key, item]))
            .collect(),
    ))
}

/// A key by its own text, or else by its label in any case.
fn find_key(spec: &SettingSpec, text: &str) -> Option<usize> {
    let lower = text.to_lowercase();
    spec.keys
        .iter()
        .position(|(key, _)| plain(key) == text)
        .or_else(|| {
            spec.keys
                .iter()
                .position(|(_, label)| label.to_lowercase() == lower)
        })
}

#[cfg(test)]
#[path = "values_tests.rs"]
mod tests;
