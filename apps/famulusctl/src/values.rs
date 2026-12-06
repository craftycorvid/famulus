// SPDX-License-Identifier: GPL-3.0-or-later
//! Setting values on the command line: each kind's short form, `--json`, and
//! the same short form back for printing.

use famulus_model::{Choice, EffectSpec, Kind, ParamKind, SettingSpec};
use serde_json::{Map, Value, json};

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
        Kind::Gradient => gradient(text),
        Kind::Effect => effect(spec, text, current),
    }
}

fn integer(text: &str) -> Result<Value, String> {
    text.parse::<i64>()
        .map(Value::from)
        .map_err(|_| format!("{text:?} isn't a whole number"))
}

/// A steady `#rrggbb`, or `<ms>ms <position>%:<colour>,…`; the `%` may be
/// left out, as rivalcfg allows.
fn gradient(text: &str) -> Result<Value, String> {
    if text.starts_with('#') {
        return Ok(Value::String(text.into()));
    }
    let form = || format!("expected #rrggbb, or <ms>ms <position>%:<colour>,…, not {text:?}");
    let (duration, stops) = text.split_once(char::is_whitespace).ok_or_else(form)?;
    let duration: i64 = duration
        .strip_suffix("ms")
        .and_then(|ms| ms.parse().ok())
        .ok_or_else(form)?;
    let stops = stops
        .split(',')
        .map(|stop| {
            let (position, color) = stop.trim().split_once(':').ok_or_else(form)?;
            let position = position.trim();
            let position: i64 = position
                .strip_suffix('%')
                .unwrap_or(position)
                .parse()
                .map_err(|_| format!("{position:?} isn't a position from 0% to 100%"))?;
            Ok(json!([position, color.trim()]))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(json!({"duration": duration, "stops": stops}))
}

/// `<effect> <parameter>=<value>,…`. A parameter left out keeps the current
/// value's when the effect stays the same, or else takes its default.
fn effect(spec: &SettingSpec, text: &str, current: Option<&Value>) -> Result<Value, String> {
    let (name, rest) = text
        .split_once(char::is_whitespace)
        .map_or((text, ""), |(name, rest)| (name, rest.trim()));
    let effect = find_effect(spec, name).ok_or_else(|| {
        let labels: Vec<&str> = spec.effects.iter().map(|e| e.label.as_str()).collect();
        format!("{name:?} isn't one of the effects: {}", labels.join(", "))
    })?;
    let same = current
        .and_then(Value::as_object)
        .filter(|current| current.get("effect") == Some(&effect.value));
    let mut values: Vec<Option<Value>> = effect
        .params
        .iter()
        .map(|p| {
            same.and_then(|current| current.get(&p.key))
                .cloned()
                .or_else(|| p.default.clone())
        })
        .collect();
    for part in rest.split(',').filter(|part| !part.trim().is_empty()) {
        let (key, item) = part
            .split_once('=')
            .ok_or_else(|| format!("expected <parameter>=<value>, not {:?}", part.trim()))?;
        let (key, item) = (key.trim(), item.trim());
        let index = find_param(effect, key).ok_or_else(|| {
            format!(
                "{} has no parameter {key:?}; it takes {}",
                effect.label,
                param_keys(effect)
            )
        })?;
        let param = &effect.params[index];
        values[index] = Some(match param.kind {
            ParamKind::Range => integer(item)?,
            ParamKind::Choice => find_choice(&param.choices, item)
                .cloned()
                .ok_or_else(|| format!("{item:?} isn't one of the choices for {}", param.key))?,
            ParamKind::Color => Value::String(item.into()),
        });
    }
    let missing: Vec<&str> = effect
        .params
        .iter()
        .zip(&values)
        .filter(|(_, value)| value.is_none())
        .map(|(p, _)| p.key.as_str())
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "{} needs {}: there's no current value or default for it",
            effect.label,
            missing.join(", ")
        ));
    }
    let mut out = Map::new();
    out.insert("effect".into(), effect.value.clone());
    for (param, value) in effect.params.iter().zip(values) {
        out.insert(param.key.clone(), value.unwrap_or_default());
    }
    Ok(Value::Object(out))
}

/// The effect whose value reads as `text`, or else the one labelled `text` in
/// any case.
fn find_effect<'a>(spec: &'a SettingSpec, text: &str) -> Option<&'a EffectSpec> {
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

/// A parameter by its key, or else by its label, in any case.
fn find_param(effect: &EffectSpec, text: &str) -> Option<usize> {
    let lower = text.to_lowercase();
    effect
        .params
        .iter()
        .position(|p| p.key == text)
        .or_else(|| {
            effect
                .params
                .iter()
                .position(|p| p.key.to_lowercase() == lower || p.label.to_lowercase() == lower)
        })
}

fn param_keys(effect: &EffectSpec) -> String {
    if effect.params.is_empty() {
        return "none".into();
    }
    effect
        .params
        .iter()
        .map(|p| p.key.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// `key=value,...`, merged into the current value, or into the default when
/// nothing has been written. A value may hold a comma or an equals sign (a
/// `,` key): a new item starts only where a key and `=` do.
fn map(spec: &SettingSpec, text: &str, current: Option<&Value>) -> Result<Value, String> {
    let mut items: Vec<(&Value, Option<Value>)> =
        spec.keys.iter().map(|(key, _)| (key, None)).collect();
    let base = current
        .filter(|value| !value.is_null())
        .or(spec.default.as_ref());
    if let Some(Value::Array(pairs)) = base {
        for pair in pairs {
            if let Some([key, item]) = pair.as_array().map(Vec::as_slice)
                && let Some(slot) = items.iter_mut().find(|(k, _)| *k == key)
            {
                slot.1 = Some(item.clone());
            }
        }
    }
    let mut parts: Vec<String> = Vec::new();
    for fragment in text.split(',') {
        let starts_item = fragment
            .split_once('=')
            .is_some_and(|(key, _)| find_key(spec, key.trim()).is_some());
        match parts.last_mut() {
            Some(last) if !starts_item => {
                last.push(',');
                last.push_str(fragment);
            }
            _ => parts.push(fragment.into()),
        }
    }
    let mut given = Vec::new();
    for part in &parts {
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
                let choices = choices_for(spec, items[index].0);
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
