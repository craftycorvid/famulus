// SPDX-License-Identifier: GPL-3.0-or-later
//! Reprogrammable and persistent remappable keys.
//!
//! Ported from Solaar 1.1.20: logitech_receiver/settings_templates.py
//! (`ReprogrammableKeys`, `PersistentRemappableAction`), hidpp20.py
//! (`ReprogrammableKeyV4`, `KeysArrayV4`, `KeysArrayPersistent`,
//! `PersistentRemappableAction`, `get_keys`, `get_remap_keys`),
//! special_keys.py (`KEYS_Default`, `persistent_keys`, `ACTIONID`),
//! settings_validator.py (`ChoicesMapValidator`) and settings.py
//! (`Settings`). Solaar: Copyright (C) 2012-2013 Daniel Pavel, and
//! contributors; GPL-2.0-or-later.

use super::super::channel::Channel;
use super::super::hidpp::Error;
use super::super::special_keys::{CONTROL, KEYS, TASK};
use super::{Complex, Custom, Setting, at, choices, invalid, spec, word};
use famulus_model::Kind;
use serde_json::{Value, json};

const REPROG_CONTROLS_V2: u16 = 0x1B01;
const REPROG_CONTROLS_V4: u16 = 0x1B04;
const PERSISTENT_REMAPPABLE_ACTION: u16 = 0x1C00;

pub(super) const CLASSES: &[Complex] = &[
    Complex {
        class: "ReprogrammableKeys",
        feature: REPROG_CONTROLS_V4,
        min_version: 0,
        build: reprogrammable_keys,
    },
    Complex {
        class: "PersistentRemappableAction",
        feature: PERSISTENT_REMAPPABLE_ACTION,
        min_version: 0,
        build: persistent_keys,
    },
];

/// A control's name.
fn control(cid: i64) -> String {
    CONTROL
        .binary_search_by_key(&cid, |(v, _)| i64::from(*v))
        .map(|i| CONTROL[i].1.to_string())
        .unwrap_or_else(|_| format!("unknown:{cid:04X}"))
}

/// A task's name.
fn task(tid: i64) -> String {
    TASK.binary_search_by_key(&tid, |(v, _)| i64::from(*v))
        .map(|i| TASK[i].1.to_string())
        .unwrap_or_else(|_| format!("unknown:{tid:04X}"))
}

/// A value's item for `key`, in a `[[key, item], …]` map.
fn item(value: &Value, key: i64) -> Option<i64> {
    value.as_array()?.iter().find_map(|pair| {
        let pair = pair.as_array()?;
        (pair.first()?.as_i64()? == key).then(|| pair.get(1)?.as_i64())?
    })
}

/// A reprogrammable key: its control, and the controls whose tasks it can
/// be given, itself first.
struct Key {
    cid: i64,
    targets: Vec<i64>,
}

/// `ReprogrammableKeys`: each key that can be given another control's task.
struct Reprogrammable {
    keys: Vec<Key>,
    /// Every control the device has.
    cids: Vec<i64>,
}

fn reprogrammable_keys(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    // Solaar reads an older feature's keys first, which can't be remapped.
    if ch.table().has(REPROG_CONTROLS_V2) {
        return Ok(Vec::new());
    }
    let count = at(&ch.feature(REPROG_CONTROLS_V4, 0, &[])?, 0);
    // Each control: its task, its group, and the groups it can take from.
    let mut controls = Vec::new();
    for index in 0..count {
        let data = ch.feature(REPROG_CONTROLS_V4, 1, &[index])?;
        if data.is_empty() {
            return Err(Error::Invalid(format!("no key at {index}")));
        }
        controls.push((word(&data, 0), word(&data, 2), at(&data, 6), at(&data, 7)));
    }
    let mut keys = Vec::new();
    let mut labels = Vec::new();
    for &(cid, tid, _, mask) in &controls {
        if mask == 0 {
            continue;
        }
        let mut targets = vec![(cid, task(tid))];
        for group in (1..=8).filter(|g| mask & (1 << (g - 1)) != 0) {
            for &(other, other_tid, _, _) in controls.iter().filter(|c| c.2 == group) {
                let name = task(other_tid);
                if !targets.iter().any(|(c, n)| *c == other && *n == name) {
                    targets.push((other, name));
                }
            }
        }
        if targets.len() > 1 {
            labels.push((cid, targets.clone()));
            keys.push(Key {
                cid,
                targets: targets.iter().map(|(c, _)| *c).collect(),
            });
        }
    }
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let spec = spec(
        "reprogrammable-keys",
        "Key/Button Actions",
        "Change the action for the key or button.  Overridden by diversion. Changing important \
         actions (such as for the left mouse button) can result in an unusable system.",
        Kind::ChoiceMap,
    )
    .keys(
        labels
            .iter()
            .map(|(cid, _)| (json!(cid), control(*cid)))
            .collect(),
    )
    .key_choices(
        labels
            .iter()
            .map(|(cid, targets)| {
                let list = targets.iter().map(|(c, n)| (*c, n.as_str()));
                (json!(cid), choices(list))
            })
            .collect(),
    );
    let cids = controls.iter().map(|c| c.0).collect();
    Ok(vec![Setting::custom(
        "ReprogrammableKeys",
        spec,
        Reprogrammable { keys, cids },
    )])
}

impl Custom for Reprogrammable {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let mut value = Vec::with_capacity(self.keys.len());
        for key in &self.keys {
            let cid = key.cid as u16;
            // A key that was never set up reports an error: it does its own task.
            let mapped = match ch.feature(REPROG_CONTROLS_V4, 2, &cid.to_be_bytes()) {
                Ok(reply) if !reply.is_empty() => match word(&reply, 3) {
                    0 => key.cid,
                    to => to,
                },
                Ok(_) | Err(Error::Refused(_)) => key.cid,
                Err(e) => return Err(e),
            };
            if !self.cids.contains(&mapped) || !key.targets.contains(&mapped) {
                return Err(Error::Invalid(format!(
                    "{} is mapped to {}, which isn't one of its choices",
                    control(key.cid),
                    control(mapped)
                )));
            }
            value.push(json!([key.cid, mapped]));
        }
        Ok(Value::Array(value))
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let mut writes = Vec::with_capacity(self.keys.len());
        for key in &self.keys {
            let to = item(value, key.cid)
                .filter(|to| key.targets.contains(to))
                .ok_or_else(|| invalid("reprogrammable-keys", value))?;
            writes.push((key.cid as u16, to as u16));
        }
        // Every key, as Solaar writes a whole map.
        for (cid, to) in writes {
            let [c1, c2] = cid.to_be_bytes();
            let [t1, t2] = to.to_be_bytes();
            ch.feature(REPROG_CONTROLS_V4, 3, &[c1, c2, 0x00, t1, t2])?;
        }
        Ok(())
    }
}

/// `KEYS_Default`: back to the key's own action.
const DEFAULT: i64 = 0x7FFF_FFFF;
/// For the current host.
const THIS_HOST: u8 = 0xFF;

/// `ACTIONID`s.
const EMPTY: i64 = 0x00;
const KEY: i64 = 0x01;
const MOUSE: i64 = 0x02;
const HSCROLL: i64 = 0x06;
const CONSUMER: i64 = 0x07;
const POWER: i64 = 0x09;

/// `persistent_keys`: Default, nothing, then the actions of these types.
fn actions(types: &[i64]) -> Vec<(i64, String)> {
    let mut list = vec![
        (DEFAULT, "Default".to_string()),
        (0, "No Output (only as default)".to_string()),
    ];
    list.extend(
        KEYS.iter()
            .filter(|(v, _)| types.contains(&(i64::from(*v) >> 24)))
            .map(|(v, l)| (i64::from(*v), (*l).to_string())),
    );
    list
}

/// `PersistentRemappableAction`: what each key does, kept by the device.
struct Persistent {
    cids: Vec<i64>,
    /// The actions it can be given, sorted.
    actions: Vec<i64>,
}

/// `KeysArrayPersistent._query_key`: the control at `index`, and its action
/// as Solaar has it, or why Solaar can't have it.
fn query_key(ch: &mut dyn Channel, index: u8) -> Result<(i64, Result<i64, String>), Error> {
    let data = ch.feature(PERSISTENT_REMAPPABLE_ACTION, 2, &[index, THIS_HOST])?;
    if data.is_empty() {
        return Err(Error::Invalid(format!("no key at {index}")));
    }
    let cid = word(&data, 0);
    let [c1, c2] = (cid as u16).to_be_bytes();
    let mapped = ch.feature(PERSISTENT_REMAPPABLE_ACTION, 3, &[c1, c2, THIS_HOST])?;
    let (kind, code, mods) = if mapped.is_empty() {
        (0, 0, 0)
    } else {
        (
            i64::from(at(&mapped, 3)),
            word(&mapped, 4),
            i64::from(at(&mapped, 6)),
        )
    };
    let known = |value: i64| KEYS.iter().any(|(v, _)| i64::from(*v) == value);
    let action = match kind {
        EMPTY => Ok(0),
        KEY if !known((KEY << 24) | (code << 8)) => Err(format!("key code {code:#06x}")),
        HSCROLL if !known((HSCROLL << 24) | (code << 8)) => {
            Err(format!("horizontal scroll {code:#06x}"))
        }
        kind if kind > POWER => Err(format!("action type {kind:#04x}")),
        kind => Ok((kind << 24) | (code << 8) | mods),
    };
    Ok((cid, action))
}

fn persistent_keys(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let count = ch.feature(PERSISTENT_REMAPPABLE_ACTION, 1, &[])?;
    let count = at(&count, 0);
    if count == 0 {
        return Ok(Vec::new());
    }
    let capabilities = ch.feature(PERSISTENT_REMAPPABLE_ACTION, 0, &[])?;
    let capabilities = word(&capabilities, 0);
    let table = if capabilities & 0x0041 == 0x0041 {
        actions(&[KEY, CONSUMER])
    } else if capabilities & 0x0023 == 0x0023 {
        actions(&[KEY, MOUSE, HSCROLL])
    } else {
        return Ok(Vec::new());
    };
    let mut cids = Vec::new();
    for index in 0..count {
        cids.push(query_key(ch, index)?.0);
    }
    let spec = spec(
        "persistent-remappable-keys",
        "Persistent Key/Button Mapping",
        "Permanently change the mapping for the key or button. Changing important keys or \
         buttons (such as for the left mouse button) can result in an unusable system.",
        Kind::ChoiceMap,
    )
    .keys(cids.iter().map(|c| (json!(c), control(*c))).collect())
    .choices(choices(table.iter().map(|(v, l)| (*v, l.as_str()))));
    let mut actions: Vec<i64> = table.iter().map(|(v, _)| *v).collect();
    actions.sort_unstable();
    Ok(vec![Setting::custom(
        "PersistentRemappableAction",
        spec,
        Persistent { cids, actions },
    )])
}

impl Custom for Persistent {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let mut value = Vec::with_capacity(self.cids.len());
        for (index, cid) in self.cids.iter().enumerate() {
            let (_, action) = query_key(ch, index as u8)?;
            let action = action.map_err(|what| {
                Error::Invalid(format!(
                    "{} does {what}, which Solaar can't name",
                    control(*cid)
                ))
            })?;
            // An action it can't offer reads as Default.
            let action = if self.actions.binary_search(&action).is_ok() {
                action
            } else {
                DEFAULT
            };
            value.push(json!([cid, action]));
        }
        Ok(Value::Array(value))
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let mut writes = Vec::with_capacity(self.cids.len());
        for (index, cid) in self.cids.iter().enumerate() {
            let action = item(value, *cid)
                .filter(|a| self.actions.binary_search(a).is_ok())
                .ok_or_else(|| invalid("persistent-remappable-keys", value))?;
            writes.push((index as u8, *cid as u16, action));
        }
        for (index, cid, action) in writes {
            let [c1, c2] = cid.to_be_bytes();
            if action == DEFAULT {
                // Back to the key's own action, which Solaar then reads
                // again, and fails on if it can't name it.
                ch.feature(PERSISTENT_REMAPPABLE_ACTION, 5, &[c1, c2, THIS_HOST])?;
                query_key(ch, index)?.1.map_err(Error::Invalid)?;
            } else {
                let [a1, a2, a3, a4] = (action as u32).to_be_bytes();
                let data = [c1, c2, THIS_HOST, a1, a2, a3, a4];
                ch.feature(PERSISTENT_REMAPPABLE_ACTION, 4, &data)?;
            }
        }
        Ok(())
    }
}
