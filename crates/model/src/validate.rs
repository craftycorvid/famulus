// SPDX-License-Identifier: GPL-3.0-or-later
//! Checks a value against its setting's spec before any driver sees it.

use crate::{Choice, Kind, SettingSpec};
use serde_json::Value;

impl SettingSpec {
    /// The value, normalized (map pairs in key order, colours in lowercase), or
    /// the reason it isn't valid for this setting.
    pub fn validate(&self, value: &Value) -> Result<Value, String> {
        match self.kind {
            Kind::Toggle => match value {
                Value::Bool(_) => Ok(value.clone()),
                _ => Err(format!("expected true or false, not {value}")),
            },
            Kind::Choice => {
                if self.choices.iter().any(|c| c.0 == *value) {
                    Ok(value.clone())
                } else {
                    Err(format!(
                        "{value} isn't one of the choices: {}",
                        list_choices(&self.choices)
                    ))
                }
            }
            Kind::Range => self.in_range(value).map(Value::from),
            Kind::MultiRange => self.map(value, |_, item| self.in_range(item).map(Value::from)),
            Kind::ChoiceMap => self.map(value, |key, item| {
                let choices = self
                    .key_choices
                    .iter()
                    .find(|(k, _)| k == key)
                    .map(|(_, choices)| choices.as_slice())
                    .unwrap_or_default();
                if choices.iter().any(|c| c.0 == *item) {
                    Ok(item.clone())
                } else {
                    Err(format!(
                        "{item} isn't one of the choices for {}: {}",
                        self.key_label(key),
                        list_choices(choices)
                    ))
                }
            }),
            Kind::DpiPresets => {
                let Value::Array(items) = value else {
                    return Err(format!("expected a list of presets, not {value}"));
                };
                let most = self.max_items.max(1);
                if items.is_empty() || items.len() as i64 > most {
                    return Err(format!("expected 1 to {most} presets, not {}", items.len()));
                }
                items
                    .iter()
                    .map(|item| self.in_range(item).map(Value::from))
                    .collect::<Result<Vec<_>, _>>()
                    .map(Value::Array)
            }
            Kind::Color => match value {
                Value::Null if self.allow_off => Ok(Value::Null),
                Value::Null => Err("this colour can't be turned off".into()),
                Value::String(s) if is_rrggbb(s) => Ok(Value::String(s.to_ascii_lowercase())),
                _ => Err(format!("expected a colour as #rrggbb, not {value}")),
            },
            Kind::Action => match value {
                Value::Null => Ok(Value::Null),
                _ => Err(format!("an action takes no value, not {value}")),
            },
            Kind::Gradient => todo!("gradient values"),
            Kind::Text => match value {
                Value::String(_) => Ok(value.clone()),
                _ => Err(format!("expected text, not {value}")),
            },
        }
    }

    /// An integer within `minimum..=maximum`, on a `step` counted from `minimum`.
    fn in_range(&self, value: &Value) -> Result<i64, String> {
        let Some(n) = value.as_i64() else {
            return Err(format!("expected an integer, not {value}"));
        };
        let (min, max) = (self.minimum, self.maximum);
        if n < min || n > max {
            return Err(format!("{n} is outside {min} to {max}"));
        }
        if self.step > 1 && (n - min) % self.step != 0 {
            return Err(format!("{n} isn't on a step of {} from {min}", self.step));
        }
        Ok(n)
    }

    /// `[[key, item], …]` with every key exactly once, each item checked by
    /// `check`, returned in the spec's key order.
    fn map(
        &self,
        value: &Value,
        check: impl Fn(&Value, &Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let Value::Array(pairs) = value else {
            return Err(format!(
                "expected a list of [key, value] pairs, not {value}"
            ));
        };
        let mut items: Vec<Option<Value>> = vec![None; self.keys.len()];
        for pair in pairs {
            let [key, item] = pair.as_array().map(Vec::as_slice).unwrap_or_default() else {
                return Err(format!("expected a [key, value] pair, not {pair}"));
            };
            let Some(index) = self.keys.iter().position(|(k, _)| k == key) else {
                return Err(format!("{key} isn't one of the keys: {}", self.list_keys()));
            };
            if items[index].is_some() {
                return Err(format!("{} is given twice", self.key_label(key)));
            }
            items[index] =
                Some(check(key, item).map_err(|e| format!("{}: {e}", self.key_label(key)))?);
        }
        self.keys
            .iter()
            .zip(items)
            .map(|((key, label), item)| match item {
                Some(item) => Ok(Value::Array(vec![key.clone(), item])),
                None => Err(format!("{label} is missing")),
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array)
    }

    fn key_label(&self, key: &Value) -> String {
        self.keys
            .iter()
            .find(|(k, _)| k == key)
            .map_or_else(|| key.to_string(), |(_, label)| label.clone())
    }

    fn list_keys(&self) -> String {
        self.keys
            .iter()
            .map(|(_, label)| label.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn list_choices(choices: &[Choice]) -> String {
    const SHOWN: usize = 12;
    let mut list: Vec<String> = choices
        .iter()
        .take(SHOWN)
        .map(|c| c.0.to_string())
        .collect();
    if choices.len() > SHOWN {
        list.push(format!("… ({} in all)", choices.len()));
    }
    list.join(", ")
}

fn is_rrggbb(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}
