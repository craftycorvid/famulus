// SPDX-License-Identifier: GPL-3.0-or-later
//! Zone effects: an effect and its parameters for each LED zone.
//!
//! Ported from Solaar 1.1.20: logitech_receiver/settings_templates.py
//! (`LEDZoneSetting`), hidpp20.py (`LEDParam`, `LedRampChoice`,
//! `LedFormChoices`, `LedDirectionChoices`, `LEDParamSize`, `LEDEffects`,
//! `LEDEffectSetting`, `LEDEffectInfo`, `LEDZoneLocations`, `LEDZoneInfo`,
//! `LEDEffectsInfo`) and settings_validator.py (`HeteroValidator`). Solaar:
//! Copyright (C) 2012-2013 Daniel Pavel, and contributors;
//! GPL-2.0-or-later.

use super::super::channel::Channel;
use super::super::hidpp::Error;
use super::{Complex, Custom, Setting, at, choices, invalid, spec, word};
use famulus_model::{EffectSpec, Kind, ParamSpec};
use serde_json::{Map, Value, json};

const COLOR_LED_EFFECTS: u16 = 0x8070;

pub(super) const CLASSES: &[Complex] = &[Complex {
    class: "LEDZoneSetting",
    feature: COLOR_LED_EFFECTS,
    min_version: 0,
    build: led_zones,
}];

/// `LEDParam`: an effect's parameters, in the order Solaar shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Param {
    Color,
    Speed,
    Period,
    Intensity,
    Ramp,
    Saturation,
    Form,
    Direction,
}

use Param::*;

impl Param {
    const ALL: [Param; 8] = [
        Color, Speed, Period, Intensity, Ramp, Saturation, Form, Direction,
    ];

    fn key(self) -> &'static str {
        match self {
            Color => "color",
            Speed => "speed",
            Period => "period",
            Intensity => "intensity",
            Ramp => "ramp",
            Saturation => "saturation",
            Form => "form",
            Direction => "direction",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Color => "Color",
            Speed => "Speed",
            Period => "Period",
            Intensity => "Intensity",
            Ramp => "Ramp",
            Saturation => "Saturation",
            Form => "Waveform",
            Direction => "Direction",
        }
    }

    /// `LEDParamSize`.
    fn size(self) -> usize {
        match self {
            Color => 3,
            Period => 2,
            _ => 1,
        }
    }

    /// Its field's range, where it's a range.
    fn range(self) -> Option<(i64, i64)> {
        match self {
            Speed | Saturation => Some((0, 255)),
            Period => Some((1000, 20000)),
            Intensity => Some((0, 100)),
            Color | Ramp | Form | Direction => None,
        }
    }

    /// Its field's choices, where it's a choice.
    fn choices(self) -> &'static [(i64, &'static str)] {
        match self {
            Ramp => &[(0, "Default"), (1, "Yes"), (2, "No")],
            Form => &[
                (0, "Default"),
                (1, "Sine"),
                (2, "Square"),
                (3, "Triangle"),
                (4, "Sawtooth"),
                (5, "Shark fin"),
                (6, "Exponential"),
            ],
            Direction => &[
                (0, "Cycle"),
                (1, "Right"),
                (2, "Down"),
                (3, "Center Out"),
                (4, "In"),
                (5, "Out"),
                (6, "Left"),
                (7, "Up"),
                (8, "Center In"),
            ],
            Color | Speed | Period | Intensity | Saturation => &[],
        }
    }
}

/// An entry of `LEDEffects`: an effect's ID and label, its parameters at
/// their offsets in the effect's bytes, and the defaults and ranges Solaar
/// gives some of them.
struct Effect {
    id: u16,
    label: &'static str,
    params: &'static [(Param, usize)],
    defaults: &'static [(Param, i64)],
    ranges: &'static [(Param, i64, i64)],
}

const fn effect(id: u16, label: &'static str, params: &'static [(Param, usize)]) -> Effect {
    Effect {
        id,
        label,
        params,
        defaults: &[],
        ranges: &[],
    }
}

/// `LEDEffects`.
const EFFECTS: &[Effect] = &[
    effect(0x00, "Disabled", &[]),
    effect(0x01, "Static", &[(Color, 0), (Ramp, 3)]),
    effect(0x02, "Pulse", &[(Color, 0), (Speed, 3)]),
    Effect {
        defaults: &[(Period, 5000), (Intensity, 100)],
        ..effect(0x03, "Cycle", &[(Period, 5), (Intensity, 7)])
    },
    Effect {
        defaults: &[(Period, 5000)],
        ..effect(0x04, "Wave", &[(Period, 6), (Direction, 9)])
    },
    effect(0x08, "Boot", &[]),
    effect(0x09, "Demo", &[]),
    Effect {
        defaults: &[(Period, 5000), (Intensity, 100)],
        ..effect(
            0x0A,
            "Breathe",
            &[(Color, 0), (Period, 3), (Form, 5), (Intensity, 6)],
        )
    },
    Effect {
        defaults: &[(Period, 20)],
        ranges: &[(Period, 2, 200)],
        ..effect(0x0B, "Ripple", &[(Color, 0), (Period, 4)])
    },
    effect(0x0E, "Decomposition", &[(Period, 6), (Intensity, 8)]),
    effect(0x0F, "Signature1", &[(Period, 5), (Intensity, 7)]),
    effect(0x10, "Signature2", &[(Period, 5), (Intensity, 7)]),
    Effect {
        defaults: &[(Saturation, 255), (Period, 5000), (Intensity, 100)],
        ..effect(
            0x15,
            "Cycle",
            &[(Saturation, 1), (Period, 6), (Intensity, 8)],
        )
    },
    Effect {
        defaults: &[(Saturation, 255), (Period, 5000), (Intensity, 100)],
        ..effect(
            0x16,
            "Wave",
            &[(Saturation, 1), (Period, 6), (Intensity, 8), (Direction, 9)],
        )
    },
    Effect {
        defaults: &[(Saturation, 255), (Period, 20)],
        ranges: &[(Period, 2, 200)],
        ..effect(0x17, "Ripple", &[(Color, 0), (Saturation, 3), (Period, 6)])
    },
    // Host-side in Solaar: a dim ramp, with no effect of its own.
    effect(0x80, "Dim", &[(Intensity, 0)]),
];

fn known(id: u16) -> Option<&'static Effect> {
    EFFECTS.iter().find(|e| e.id == id)
}

impl Effect {
    /// Its parameters in the order Solaar shows them, with their offsets.
    fn ordered(&self) -> impl Iterator<Item = (Param, usize)> + '_ {
        Param::ALL.into_iter().filter_map(|p| {
            self.params
                .iter()
                .find(|(q, _)| *q == p)
                .map(|&(_, offset)| (p, offset))
        })
    }

    fn range(&self, param: Param) -> Option<(i64, i64)> {
        self.ranges
            .iter()
            .find(|r| r.0 == param)
            .map(|&(_, low, high)| (low, high))
            .or_else(|| param.range())
    }

    fn spec(&self) -> EffectSpec {
        let params = self
            .ordered()
            .map(|(param, _)| {
                let spec = if param == Color {
                    ParamSpec::color(param.key(), param.label())
                } else if let Some((low, high)) = self.range(param) {
                    ParamSpec::range(param.key(), param.label(), low, high)
                } else {
                    ParamSpec::choice(
                        param.key(),
                        param.label(),
                        choices(param.choices().iter().copied()),
                    )
                };
                match self.defaults.iter().find(|d| d.0 == param) {
                    Some(&(_, value)) => spec.default_value(json!(value)),
                    None => spec,
                }
            })
            .collect();
        EffectSpec {
            value: json!(self.id),
            label: self.label.into(),
            params,
        }
    }

    /// `LEDEffectSetting.from_bytes`: its parameters, after the effect's
    /// index, as a value.
    fn decode(&self, bytes: &[u8]) -> Value {
        let mut value = Map::new();
        value.insert("effect".into(), json!(self.id));
        for &(param, offset) in self.params {
            let start = 1 + offset;
            let number =
                (start..start + param.size()).fold(0i64, |n, i| (n << 8) | i64::from(at(bytes, i)));
            let item = if param == Color {
                json!(format!("#{number:06x}"))
            } else {
                json!(number)
            };
            value.insert(param.key().into(), item);
        }
        Value::Object(value)
    }

    /// `LEDEffectSetting.to_bytes`: its parameters' ten bytes, each checked.
    fn encode(&self, value: &Value, name: &str) -> Result<[u8; 10], Error> {
        let mut bytes = [0u8; 10];
        for &(param, offset) in self.params {
            let item = value.get(param.key());
            let number = if param == Color {
                item.and_then(Value::as_str)
                    .and_then(|c| c.strip_prefix('#'))
                    .filter(|hex| hex.len() == 6)
                    .and_then(|hex| i64::from_str_radix(hex, 16).ok())
            } else {
                item.and_then(Value::as_i64)
                    .filter(|n| match self.range(param) {
                        Some((low, high)) => (low..=high).contains(n),
                        None => param.choices().iter().any(|c| c.0 == *n),
                    })
            }
            .ok_or_else(|| invalid(name, value))?;
            let size = param.size();
            bytes[offset..offset + size].copy_from_slice(&number.to_be_bytes()[8 - size..]);
        }
        Ok(bytes)
    }
}

/// `LEDZoneLocations`.
fn location_name(location: i64) -> Option<&'static str> {
    Some(match location {
        0x00 => "Unknown Location",
        0x01 => "Primary",
        0x02 => "Logo",
        0x03 => "Left Side",
        0x04 => "Right Side",
        0x05 => "Combined",
        0x06 => "Primary 1",
        0x07 => "Primary 2",
        0x08 => "Primary 3",
        0x09 => "Primary 4",
        0x0A => "Primary 5",
        0x0B => "Primary 6",
        _ => return None,
    })
}

/// A zone's setting: its index, and the effects it offers, each as the
/// device's own index for it and its ID.
struct Zone {
    name: String,
    index: u8,
    effects: Vec<(u8, u16)>,
    readable: bool,
}

/// `LEDZoneSetting`: a setting for each zone `LEDEffectsInfo` finds.
fn led_zones(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let info = ch.feature(COLOR_LED_EFFECTS, 0, &[])?;
    let count = at(&info, 0);
    let readable = word(&info, 3) & 0x01 != 0;
    let mut built = Vec::new();
    for index in 0..count {
        let zone = ch.feature(COLOR_LED_EFFECTS, 1, &[index, 0xFF, 0x00])?;
        let location = word(&zone, 1);
        let mut effects = Vec::new();
        for e in 0..at(&zone, 3) {
            let effect = ch.feature(COLOR_LED_EFFECTS, 2, &[index, e, 0x00])?;
            effects.push((at(&effect, 1), word(&effect, 2) as u16));
        }
        let name = format!("led_zone_{location}");
        let label = match location_name(location) {
            Some(named) => format!("LEDs {named}"),
            None => format!("LEDs {location}"),
        };
        let mut spec = spec(
            &name,
            &label,
            "Set effect for LED Zone. LED Control needs to be enabled.",
            Kind::Effect,
        )
        .effects(
            effects
                .iter()
                .filter_map(|&(_, id)| known(id))
                .map(Effect::spec)
                .collect(),
        );
        if !readable {
            spec = spec.write_only();
        }
        built.push(Setting::custom(
            "LEDZoneSetting",
            spec,
            Zone {
                name,
                index,
                effects,
                readable,
            },
        ));
    }
    Ok(built)
}

impl Custom for Zone {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        if !self.readable {
            return Err(Error::Invalid(format!("{} can't be read", self.name)));
        }
        let reply = ch.feature(COLOR_LED_EFFECTS, 14, &[self.index])?;
        let index = at(&reply, 0);
        let effect = self
            .effects
            .iter()
            .find(|e| e.0 == index)
            .and_then(|&(_, id)| known(id))
            .ok_or_else(|| {
                Error::Invalid(format!(
                    "{} reports effect {index}, which Solaar doesn't know",
                    self.name
                ))
            })?;
        Ok(effect.decode(&reply))
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let id = value
            .get("effect")
            .and_then(Value::as_u64)
            .and_then(|id| u16::try_from(id).ok());
        let (index, effect) = id
            .and_then(|id| {
                let &(index, _) = self.effects.iter().find(|e| e.1 == id)?;
                Some((index, known(id)?))
            })
            .ok_or_else(|| invalid(&self.name, value))?;
        let bytes = effect.encode(value, &self.name)?;
        let mut data = vec![self.index, index];
        data.extend_from_slice(&bytes);
        ch.feature(COLOR_LED_EFFECTS, 3, &data).map(drop)
    }
}
