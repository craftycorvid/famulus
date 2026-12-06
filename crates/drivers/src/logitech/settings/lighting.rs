// SPDX-License-Identifier: GPL-3.0-or-later
//! Backlights and brightness.
//!
//! Ported from Solaar 1.1.20: logitech_receiver/settings_templates.py
//! (`Backlight2`, `Backlight2Level`, `Backlight2Duration` and its three
//! subclasses, `BrightnessControl`, `halving_marks`), hidpp20.py
//! (`Backlight`), settings_validator.py (`ChoicesValidator`,
//! `RangeValidator`) and settings.py (`Setting`). Solaar: Copyright (C)
//! 2012-2013 Daniel Pavel, and contributors; GPL-2.0-or-later.

use super::super::channel::Channel;
use super::super::hidpp::Error;
use super::{Complex, Custom, Setting, at, choices, invalid, spec, word};
use famulus_model::Kind;
use serde_json::{Value, json};

const BACKLIGHT2: u16 = 0x1982;
const BRIGHTNESS_CONTROL: u16 = 0x8040;

pub(super) const CLASSES: &[Complex] = &[
    Complex {
        class: "Backlight2",
        feature: BACKLIGHT2,
        min_version: 0,
        build: backlight,
    },
    Complex {
        class: "Backlight2Level",
        feature: BACKLIGHT2,
        min_version: 3,
        build: backlight_level,
    },
    Complex {
        class: "Backlight2DurationHandsOut",
        feature: BACKLIGHT2,
        min_version: 3,
        build: |_, _| Ok(vec![Delay::HANDS_OUT.setting()]),
    },
    Complex {
        class: "Backlight2DurationHandsIn",
        feature: BACKLIGHT2,
        min_version: 3,
        build: |_, _| Ok(vec![Delay::HANDS_IN.setting()]),
    },
    Complex {
        class: "Backlight2DurationPowered",
        feature: BACKLIGHT2,
        min_version: 3,
        build: |_, _| Ok(vec![Delay::POWERED.setting()]),
    },
    Complex {
        class: "BrightnessControl",
        feature: BRIGHTNESS_CONTROL,
        min_version: 0,
        build: brightness,
    },
];

/// `Backlight`: feature 0x1982's state, read and written whole. Solaar
/// reads it once and keeps it; Famulus reads it for each read and write.
struct State {
    enabled: u8,
    options: u8,
    supported: u8,
    level: u8,
    /// Hands out, hands in, and powered, in 5-second units.
    delays: [u16; 3],
}

/// Backlight2's support bits.
const AUTO: u8 = 0x08;
const TEMPORARY: u8 = 0x10;
const PERMANENT: u8 = 0x20;
/// The manual mode, the only one the level is written in.
const MANUAL: u8 = 3;
/// `Backlight2`'s choice for a backlight that's off.
const DISABLED: i64 = 0xFF;

impl State {
    fn read(ch: &mut dyn Channel) -> Result<Self, Error> {
        let r = ch.feature(BACKLIGHT2, 0, &[])?;
        if r.len() < 12 {
            return Err(Error::Invalid("the backlight's state is cut short".into()));
        }
        let delay = |i: usize| u16::from_le_bytes([r[i], r[i + 1]]);
        Ok(Self {
            enabled: r[0],
            options: r[1],
            supported: r[2],
            level: r[5],
            delays: [delay(6), delay(8), delay(10)],
        })
    }

    fn mode(&self) -> u8 {
        (self.options >> 3) & 0x03
    }

    /// `Backlight.write`, in `mode`: the level is sent only in manual mode.
    fn write(&self, ch: &mut dyn Channel, mode: u8) -> Result<(), Error> {
        let options = (self.options & 0x07) | (mode << 3);
        let level = if mode == MANUAL { self.level } else { 0 };
        let mut data = vec![self.enabled, options, 0xFF, level];
        for delay in self.delays {
            data.extend_from_slice(&delay.to_le_bytes());
        }
        ch.feature(BACKLIGHT2, 1, &data).map(drop)
    }
}

/// `Backlight2`: off, or on in one of the modes it supports.
struct Mode {
    choices: Vec<i64>,
}

fn backlight(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let supported = State::read(ch)?.supported;
    let mut list = vec![(DISABLED, "Disabled")];
    if supported & AUTO != 0 {
        list.push((1, "Automatic"));
    }
    if supported & PERMANENT != 0 {
        list.push((i64::from(MANUAL), "Manual"));
    }
    if supported & (AUTO | TEMPORARY | PERMANENT) == 0 {
        list.push((0, "Enabled"));
    }
    // Solaar's choices are in order of value, and there must be two.
    list.sort_by_key(|c| c.0);
    if list.len() < 2 {
        return Err(Error::Invalid("the backlight has one mode".into()));
    }
    let spec = spec(
        "backlight",
        "Backlight",
        "Illumination level on keyboard.  Changes made are only applied in Manual mode.",
        Kind::Choice,
    )
    .choices(choices(list.iter().copied()));
    let choices = list.iter().map(|c| c.0).collect();
    Ok(vec![Setting::custom("Backlight2", spec, Mode { choices })])
}

impl Custom for Mode {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let state = State::read(ch)?;
        let value = if state.enabled == 0 {
            DISABLED
        } else {
            i64::from(state.mode())
        };
        if !self.choices.contains(&value) {
            return Err(Error::Invalid(format!(
                "the backlight is in mode {value}, which isn't one of its choices"
            )));
        }
        Ok(json!(value))
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let choice = value
            .as_i64()
            .filter(|v| self.choices.contains(v))
            .ok_or_else(|| invalid("backlight", value))?;
        let mut state = State::read(ch)?;
        let mode = if choice == DISABLED {
            state.mode()
        } else {
            choice as u8
        };
        state.enabled = u8::from(choice != DISABLED);
        state.write(ch, mode)
    }
}

/// `Backlight2Level`: the level used in manual mode, from 0.
struct Level {
    max: i64,
}

fn backlight_level(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let reply = ch.feature(BACKLIGHT2, 2, &[])?;
    if reply.is_empty() {
        return Err(Error::Invalid(
            "the backlight's levels can't be read".into(),
        ));
    }
    let levels = i64::from(at(&reply, 0));
    if levels <= 1 {
        return Ok(Vec::new());
    }
    let max = levels - 1;
    let spec = spec(
        "backlight_level",
        "Backlight Level",
        "Illumination level on keyboard when in Manual mode.",
        Kind::Range,
    )
    .range(0, max, 1);
    Ok(vec![Setting::custom(
        "Backlight2Level",
        spec,
        Level { max },
    )])
}

impl Level {
    fn level(&self, state: &State) -> Result<i64, Error> {
        let level = i64::from(state.level);
        if level > self.max {
            return Err(Error::Invalid(format!(
                "backlight level {level} is past {}",
                self.max
            )));
        }
        Ok(level)
    }
}

impl Custom for Level {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let state = State::read(ch)?;
        Ok(json!(self.level(&state)?))
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let level = value
            .as_i64()
            .filter(|v| (0..=self.max).contains(v))
            .ok_or_else(|| invalid("backlight_level", value))?;
        let mut state = State::read(ch)?;
        if self.level(&state)? == level {
            return Ok(());
        }
        state.level = level as u8;
        state.write(ch, state.mode())
    }
}

/// `Backlight2Duration`: one of the delays before the backlight fades, in
/// seconds, kept by the device in 5-second units.
#[derive(Clone, Copy)]
struct Delay {
    class: &'static str,
    name: &'static str,
    label: &'static str,
    description: &'static str,
    /// Its place among the state's delays.
    index: usize,
}

/// Solaar's bounds: up to 10 minutes, though the device takes 2 hours.
const DELAY_MIN: i64 = 1;
const DELAY_MAX: i64 = 600;

impl Delay {
    const HANDS_OUT: Self = Self {
        class: "Backlight2DurationHandsOut",
        name: "backlight_duration_hands_out",
        label: "Backlight Delay Hands Out",
        description: "Delay in seconds until backlight fades out with hands away from keyboard.",
        index: 0,
    };
    const HANDS_IN: Self = Self {
        class: "Backlight2DurationHandsIn",
        name: "backlight_duration_hands_in",
        label: "Backlight Delay Hands In",
        description: "Delay in seconds until backlight fades out with hands near keyboard.",
        index: 1,
    };
    const POWERED: Self = Self {
        class: "Backlight2DurationPowered",
        name: "backlight_duration_powered",
        label: "Backlight Delay Powered",
        description: "Delay in seconds until backlight fades out with external power.",
        index: 2,
    };

    fn setting(self) -> Setting {
        let spec = spec(self.name, self.label, self.description, Kind::Range)
            .range(DELAY_MIN, DELAY_MAX, 1);
        Setting::custom(self.class, spec, self)
    }

    fn seconds(&self, state: &State) -> Result<i64, Error> {
        let seconds = i64::from(state.delays[self.index]) * 5;
        if !(DELAY_MIN..=DELAY_MAX).contains(&seconds) {
            return Err(Error::Invalid(format!(
                "{} is {seconds} seconds, out of range",
                self.name
            )));
        }
        Ok(seconds)
    }
}

impl Custom for Delay {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let state = State::read(ch)?;
        Ok(json!(self.seconds(&state)?))
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let seconds = value
            .as_i64()
            .filter(|v| (DELAY_MIN..=DELAY_MAX).contains(v))
            .ok_or_else(|| invalid(self.name, value))?;
        let mut state = State::read(ch)?;
        if self.seconds(&state)? == seconds {
            return Ok(());
        }
        // Rounded up to 5-second units, and sent only if that changes it.
        let units = ((seconds + 4) / 5) as u16;
        if units == state.delays[self.index] {
            return Ok(());
        }
        state.delays[self.index] = units;
        state.write(ch, state.mode())
    }
}

/// `BrightnessControl`: a brightness from its minimum, or from 0 where it
/// can be switched off, snapped to the device's halving steps.
struct Brightness {
    /// The lowest brightness when on.
    min: i64,
    max: i64,
    on_off: bool,
    steps: u8,
}

/// Brightness Control's capability: it can be switched off and on.
const ON_OFF: u8 = 0x04;

fn brightness(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let r = ch.feature(BRIGHTNESS_CONTROL, 0, &[])?;
    if r.is_empty() {
        return Err(Error::Invalid("the brightness range can't be read".into()));
    }
    let brightness = Brightness {
        max: word(&r, 0),
        steps: at(&r, 2) & 0x0F,
        on_off: at(&r, 3) & ON_OFF != 0,
        min: word(&r, 4),
    };
    if brightness.max <= brightness.min {
        return Err(Error::Invalid(format!(
            "brightness from {} to {}",
            brightness.min, brightness.max
        )));
    }
    let spec = spec(
        "brightness_control",
        "Brightness Control",
        "Control overall brightness",
        Kind::Range,
    )
    .range(brightness.floor(), brightness.max, 1);
    Ok(vec![Setting::custom("BrightnessControl", spec, brightness)])
}

impl Brightness {
    /// The lowest value: 0 if it can be switched off.
    fn floor(&self) -> i64 {
        if self.on_off { 0 } else { self.min }
    }

    /// `halving_marks`: from the maximum down by halves, rounded up, one
    /// fewer than the steps, and 0. A value goes to the nearest, the higher
    /// of two, or to 0 if it's 0 or less.
    fn snap(&self, value: i64) -> i64 {
        if self.steps < 2 || self.max <= 0 {
            return value;
        }
        if value <= 0 {
            return 0;
        }
        let mut marks: Vec<i64> = (0..self.steps - 1)
            .map(|i| {
                let d = 1i64 << i;
                (self.max + d - 1) / d
            })
            .collect();
        marks.sort_unstable();
        marks.dedup();
        marks
            .iter()
            .rev()
            .copied()
            .min_by_key(|m| (m - value).abs())
            .unwrap_or(value)
    }

    /// Its brightness: 0 while it's off.
    fn read_raw(&self, ch: &mut dyn Channel) -> Result<i64, Error> {
        if self.on_off {
            let on = ch.feature(BRIGHTNESS_CONTROL, 3, &[])?;
            if at(&on, 0) & 0x01 == 0 {
                return Ok(0);
            }
        }
        Ok(word(&ch.feature(BRIGHTNESS_CONTROL, 1, &[])?, 0))
    }

    fn checked(&self, value: i64) -> Result<i64, Error> {
        if !(self.floor()..=self.max).contains(&value) {
            return Err(Error::Invalid(format!(
                "brightness {value} is out of range"
            )));
        }
        Ok(value)
    }
}

impl Custom for Brightness {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let value = self.read_raw(ch)?;
        Ok(json!(self.checked(value)?))
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let value = value
            .as_i64()
            .ok_or_else(|| invalid("brightness_control", value))?;
        let value = self.snap(value);
        // Solaar reads the current brightness before it checks the new one.
        let current = self.read_raw(ch)?;
        if !(self.floor()..=self.max).contains(&value) {
            return Err(invalid("brightness_control", value));
        }
        if self.checked(current)? == value {
            return Ok(());
        }
        if self.on_off {
            let off = value < self.min;
            ch.feature(BRIGHTNESS_CONTROL, 4, &[u8::from(!off)])?;
            if off {
                return Ok(());
            }
        }
        ch.feature(BRIGHTNESS_CONTROL, 2, &(value as u16).to_be_bytes())
            .map(drop)
    }
}
