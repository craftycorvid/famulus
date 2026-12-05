// SPDX-License-Identifier: GPL-3.0-or-later
//! The one-time import of rivalcfg's last-written values (P7).
//!
//! rivalcfg keeps whatever its `set_<setting>()` was given: a command-line
//! string, one of its profile's defaults, or a value from a program using it
//! as a library (the prototype). This turns each into Famulus form as rivalcfg
//! would have read it, then checks it against the setting's spec.
//!
//! Ported from rivalcfg 4.17.0: `get_xdg_config_home` and `get_settings_path`
//! in `rivalcfg/mouse_settings.py`; `NAMED_COLORS`, `is_color`,
//! `parse_color_string` and `parse_color_gradient_string` in
//! `rivalcfg/color_helpers.py`; `parse_param_string` in `rivalcfg/helpers.py`;
//! and the value parsing of `rivalcfg/handlers/choice.py`,
//! `multidpi_range*.py`, `reactive_rgbcolor.py`, `rgbcolor.py`,
//! `rgbgradient.py` and `buttons/buttons.py`. rivalcfg is by Fabien Loison
//! and contributors, under the WTFPL; its files carry no copyright line.

use famulus_devicedb::{Codec, Family, Model, SettingDef, families};
use famulus_model::Kind;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What an import found: values in Famulus form, and a line for each value
/// it dropped.
#[derive(Debug, Default)]
pub struct Imported {
    pub values: Map<String, Value>,
    pub warnings: Vec<String>,
}

/// Python's `os.path.expanduser("~")`.
const HOME: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

/// rivalcfg's gradient duration when none is given.
const DEFAULT_DURATION: i64 = 1000;

const NAMED_COLORS: [(&str, &str); 16] = [
    ("white", "#ffffff"),
    ("silver", "#c0c0c0"),
    ("gray", "#808080"),
    ("black", "#000000"),
    ("red", "#ff0000"),
    ("maroon", "#800000"),
    ("yellow", "#ffff00"),
    ("olive", "#808000"),
    ("lime", "#00ff00"),
    ("green", "#008000"),
    ("aqua", "#00ffff"),
    ("teal", "#008080"),
    ("blue", "#0000ff"),
    ("navy", "#000080"),
    ("fuchsia", "#ff00ff"),
    ("purple", "#800080"),
];

/// Where rivalcfg keeps its settings, with `var` reading the environment:
/// `$XDG_CONFIG_HOME/rivalcfg` when that's set and not empty, otherwise
/// `~/.config/rivalcfg`, on every OS.
pub fn rivalcfg_dir(var: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |name: &str| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let config = set("XDG_CONFIG_HOME").or_else(|| Some(set(HOME)?.join(".config")))?;
    Some(config.join("rivalcfg"))
}

/// rivalcfg's last-written values for the model `key`, from `dir`. Each of
/// the model's USB IDs has a file; the most recently modified one wins
/// whole. Only reads.
pub fn import(dir: &Path, key: &str) -> Imported {
    let mut imported = Imported::default();
    let Some((family, model)) = model(key) else {
        return imported;
    };
    let newest = model
        .usb
        .iter()
        .map(|(_, usb)| {
            dir.join(format!(
                "{:04x}_{:04x}.device.json",
                usb.vendor, usb.product
            ))
        })
        .filter_map(|path| {
            let meta = fs::metadata(&path).ok().filter(|meta| meta.is_file())?;
            Some((meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), path))
        })
        .max_by_key(|(modified, _)| *modified);
    let Some((_, path)) = newest else {
        return imported;
    };
    let file = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut warn = |what: String| {
        imported
            .warnings
            .push(format!("rivalcfg's {file}: {what}; not imported"))
    };
    let profile = match fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|text| {
            serde_json::from_str::<Value>(&text).map_err(|e| format!("not JSON ({e})"))
        }) {
        Ok(Value::Object(mut profiles)) => profiles.remove("default"),
        Ok(_) => None,
        Err(why) => {
            warn(why);
            return imported;
        }
    };
    let Some(Value::Object(values)) = profile else {
        warn("no \"default\" profile".into());
        return imported;
    };
    let mut found = Map::new();
    for (id, value) in values {
        let Some(def) = family.settings.iter().find(|s| s.id == id) else {
            warn(format!("{id}: the {} has no such setting", model.name));
            continue;
        };
        match convert(def, &value).and_then(|v| def.spec().validate(&v)) {
            Ok(v) => {
                found.insert(id, v);
            }
            Err(why) => warn(format!("{id} = {value}: {why}")),
        }
    }
    imported.values = found;
    imported
}

fn model(key: &str) -> Option<(&'static Family, &'static Model)> {
    families().iter().find_map(|family| {
        let model = family.models.iter().find(|m| m.key == key)?;
        Some((family, model))
    })
}

/// A stored value in Famulus form, before its spec checks it.
fn convert(def: &SettingDef, value: &Value) -> Result<Value, String> {
    match def.kind {
        Kind::Choice => choice(def, value),
        Kind::Range => integer(value).map(Value::from),
        Kind::DpiPresets => {
            let xy = matches!(def.codec, Codec::MultiDpiRangeChoiceXy { .. });
            dpi_presets(value, xy)
        }
        Kind::Color if def.allow_off && is_off(value) => Ok(Value::Null),
        Kind::Color => color(value).map(Value::from),
        Kind::Gradient => gradient(value),
        Kind::ChoiceMap => buttons(def, value),
        Kind::Action => Err("an action has no value to keep".into()),
        other => Err(format!("rivalcfg has no {other:?} settings")),
    }
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).expect("the build checked the definitions' JSON")
}

/// Python's `str()` of a value rivalcfg compares as text.
fn python_str(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
        _ => None,
    }
}

/// `choice`: rivalcfg matches `str(value)` against `str(key)`.
fn choice(def: &SettingDef, value: &Value) -> Result<Value, String> {
    let wanted = python_str(value);
    def.choices
        .iter()
        .map(|c| json(c.value))
        .find(|candidate| wanted.is_some() && python_str(candidate) == wanted)
        .ok_or_else(|| "not one of the choices".into())
}

/// A whole number as Python's `int()` makes one: from a number, truncating,
/// or from a string of digits.
fn integer(value: &Value) -> Result<i64, String> {
    let n = match value {
        Value::Number(n) => n.as_i64().or_else(|| {
            n.as_f64()
                .filter(|f| f.is_finite() && f.abs() < 1e15)
                .map(|f| f.trunc() as i64)
        }),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    };
    n.ok_or_else(|| format!("{value} isn't a whole number"))
}

/// The `multidpi_range*` handlers: a number, a list, or a string of
/// comma-separated presets; with `xy`, each preset may be `x:y` or `[x, y]`,
/// and Famulus keeps one DPI for both.
fn dpi_presets(value: &Value, xy: bool) -> Result<Value, String> {
    let items: Vec<Value> = match value {
        Value::Number(_) => vec![value.clone()],
        Value::Array(items) => items.clone(),
        Value::String(text) => text
            .replace(' ', "")
            .split(',')
            .map(|item| Value::String(item.into()))
            .collect(),
        _ => return Err("not a DPI or a list of them".into()),
    };
    let preset = |item: &Value| -> Result<i64, String> {
        let (x, y) = match item {
            Value::String(text) if xy && text.contains(':') => {
                let (x, y) = text.split_once(':').unwrap_or_default();
                (integer(&json!(x))?, integer(&json!(y))?)
            }
            Value::Array(pair) if xy => match pair.as_slice() {
                [both] => (integer(both)?, integer(both)?),
                [x, y] => (integer(x)?, integer(y)?),
                _ => return Err(format!("{item} isn't an x, y pair")),
            },
            other => {
                let dpi = integer(other)?;
                (dpi, dpi)
            }
        };
        if x != y {
            return Err(format!("{x}:{y} has different x and y DPIs"));
        }
        Ok(x)
    };
    let dpis = items.iter().map(preset).collect::<Result<Vec<_>, _>>()?;
    Ok(json!(dpis))
}

/// `reactive_rgbcolor`'s off: nothing, "off" or "disable".
fn is_off(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => ["off", "disable"].contains(&text.to_lowercase().as_str()),
        _ => false,
    }
}

/// `is_color`: a name, or `#rgb`, `rgb`, `#rrggbb` or `rrggbb`.
fn is_color(text: &str) -> bool {
    let lower = text.to_lowercase();
    let hex = lower.strip_prefix('#').unwrap_or(&lower);
    NAMED_COLORS.iter().any(|(name, _)| *name == lower)
        || ((hex.len() == 3 || hex.len() == 6) && hex.chars().all(|c| c.is_ascii_hexdigit()))
}

/// A colour string or an `[r, g, b]` list, as `#rrggbb`.
fn color(value: &Value) -> Result<String, String> {
    match value {
        Value::String(text) if is_color(text) => {
            let lower = text.to_lowercase();
            if let Some((_, hex)) = NAMED_COLORS.iter().find(|(name, _)| *name == lower) {
                return Ok((*hex).into());
            }
            let hex = lower.strip_prefix('#').unwrap_or(&lower);
            let hex: String = match hex.len() {
                // #f00 is #ff0000.
                3 => hex.chars().flat_map(|c| [c, c]).collect(),
                _ => hex.into(),
            };
            Ok(format!("#{hex}"))
        }
        Value::Array(channels) if channels.len() == 3 => {
            let channels: Option<Vec<u8>> = channels
                .iter()
                .map(|c| c.as_u64().and_then(|c| u8::try_from(c).ok()))
                .collect();
            channels
                .map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]))
                .ok_or_else(|| "not a colour".into())
        }
        _ => Err("not a colour".into()),
    }
}

/// `parse_param_string`: `name(key=value; key=value)`, or `None` where
/// rivalcfg raises. A key given twice keeps its last value.
fn param_string(text: &str) -> Option<(String, Vec<(String, String)>)> {
    let text = text.trim_start();
    let name_end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    let (name, rest) = text.split_at(name_end);
    let separator = |c: char| c.is_whitespace() || c == ';';
    let params = rest
        .trim_start()
        .strip_prefix('(')?
        .trim_start()
        .trim_end_matches(separator)
        .strip_suffix(')')?
        .trim_end_matches(separator);
    if name.is_empty() || params.is_empty() || params.contains('\n') {
        return None;
    }
    let pairs = params
        .split(';')
        .map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (!value.contains('=')).then(|| (key.trim().into(), value.trim().into()))
        })
        .collect::<Option<_>>()?;
    Some((name.into(), pairs))
}

/// The `rgbgradient` handlers: a colour, a gradient dict, or an
/// `rgbgradient(duration=…; colors=…)` string. rivalcfg closes a gradient
/// with its first colour when it sends it; the stops here are as given.
fn gradient(value: &Value) -> Result<Value, String> {
    match value {
        Value::Array(_) => color(value).map(Value::from),
        Value::String(text) if is_color(text) => color(value).map(Value::from),
        Value::Object(dict) => {
            let duration = dict
                .get("duration")
                .map(integer)
                .transpose()?
                .unwrap_or(DEFAULT_DURATION);
            let mut stops = Vec::new();
            for stop in dict
                .get("colors")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let position = stop.get("pos").map(integer).transpose()?.unwrap_or(0);
                let color = color(stop.get("color").unwrap_or(&Value::Null))?;
                stops.push(json!([position, color]));
            }
            Ok(json!({"duration": duration, "stops": stops}))
        }
        Value::String(text) => {
            let invalid = || "not a colour or an rgbgradient(…)".to_string();
            let (name, params) = param_string(text).ok_or_else(invalid)?;
            if name != "rgbgradient" {
                return Err(invalid());
            }
            let params: BTreeMap<String, String> = params.into_iter().collect();
            if let Some(other) = params.keys().find(|k| *k != "colors" && *k != "duration") {
                return Err(format!("rgbgradient(…) has no {other}"));
            }
            let duration = match params.get("duration") {
                Some(text) => text
                    .parse()
                    .map_err(|_| format!("duration {text} isn't a whole number"))?,
                None => DEFAULT_DURATION,
            };
            let colors = params.get("colors").ok_or("rgbgradient(…) has no colors")?;
            let stops = gradient_stops(colors)?;
            Ok(json!({"duration": duration, "stops": stops}))
        }
        _ => Err("not a colour or a gradient".into()),
    }
}

/// `parse_color_gradient_string`: `0%: red, 50%: #00f`.
fn gradient_stops(text: &str) -> Result<Vec<Value>, String> {
    let text = text.replace([' ', '%'], "");
    text.split(',')
        .map(|stop| {
            let (position, color_text) = stop
                .split_once(':')
                .filter(|(_, color)| !color.contains(':'))
                .ok_or_else(|| format!("{stop} isn't <position>:<colour>"))?;
            let position: i64 = position
                .parse()
                .map_err(|_| format!("{position} isn't a position"))?;
            if !(0..=100).contains(&position) {
                return Err(format!("{position}% is outside 0–100%"));
            }
            Ok(json!([position, color(&json!(color_text))?]))
        })
        .collect()
}

/// `buttons`: a `buttons(button1=…; layout=qwerty)` string, `default`, or a
/// `{"buttons": {…}}` dict, as the full map. A button not given, or given as
/// `default`, keeps its default; names are matched as rivalcfg matches them,
/// with aliases.
fn buttons(def: &SettingDef, value: &Value) -> Result<Value, String> {
    let given: Vec<(String, Value)> = match value {
        Value::String(text) if text.to_lowercase() == "default" => Vec::new(),
        Value::String(text) => {
            let params = param_string(text)
                .filter(|(name, _)| name == "buttons")
                .map(|(_, params)| params)
                .ok_or("not a buttons(…) mapping")?;
            params
                .into_iter()
                .map(|(k, v)| (k, Value::String(v)))
                .collect()
        }
        Value::Object(dict) => match dict.get("buttons") {
            Some(Value::Object(buttons)) => buttons.clone().into_iter().collect(),
            _ => return Err("not a {\"buttons\": …} mapping".into()),
        },
        _ => return Err("not a buttons mapping".into()),
    };
    let mut chosen: BTreeMap<String, String> = BTreeMap::new();
    for (button, choice) in given {
        let button = button.to_lowercase();
        let Some(choice) = choice.as_str().map(str::to_lowercase) else {
            return Err(format!("{button}: {choice} isn't a name"));
        };
        if button == "layout" {
            if choice != "qwerty" {
                return Err(format!(
                    "the {choice} layout: rivalcfg and Famulus know only qwerty"
                ));
            }
        } else if def.keys.iter().any(|key| json(key.value) == json!(button)) {
            chosen.insert(button, choice);
        } else {
            return Err(format!("there's no button named {button}"));
        }
    }
    let default = def.default.map(json).unwrap_or(Value::Null);
    let default_of = |button: &str| {
        default
            .as_array()
            .into_iter()
            .flatten()
            .find(|pair| pair.get(0) == Some(&json!(button)))
            .and_then(|pair| pair.get(1).cloned())
    };
    let mut map = Vec::new();
    for key in def.keys {
        let button = json(key.value);
        let name = button.as_str().unwrap_or_default();
        let resolved = match chosen.get(name).filter(|choice| *choice != "default") {
            Some(choice) => resolve(def, choice)?,
            None => default_of(name).ok_or_else(|| format!("{name} has no default"))?,
        };
        map.push(json!([button, resolved]));
    }
    Ok(Value::Array(map))
}

/// The choice a name stands for, by its value or one of its aliases.
fn resolve(def: &SettingDef, name: &str) -> Result<Value, String> {
    def.choices
        .iter()
        .find(|c| json(c.value) == json!(name) || c.aliases.contains(&name))
        .map(|c| json(c.value))
        .ok_or_else(|| format!("no button, key or action named {name}"))
}
