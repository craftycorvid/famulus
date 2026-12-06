// SPDX-License-Identifier: GPL-3.0-or-later
//! The equalizer.
//!
//! Ported from Solaar 1.1.20: logitech_receiver/settings_templates.py
//! (`Equalizer`), settings_validator.py (`PackedRangeValidator`) and
//! settings.py (`RangeFieldSetting`). Solaar: Copyright (C) 2012-2013
//! Daniel Pavel, and contributors; GPL-2.0-or-later.

use super::super::channel::Channel;
use super::super::hidpp::Error;
use super::{Complex, Custom, Setting, at, invalid, spec, word};
use famulus_model::Kind;
use serde_json::{Value, json};

const EQUALIZER: u16 = 0x8310;

pub(super) const CLASSES: &[Complex] = &[Complex {
    class: "Equalizer",
    feature: EQUALIZER,
    min_version: 0,
    build: equalizer,
}];

/// `Equalizer`: a gain for each band, all in one range, one signed byte
/// each.
struct Equalizer {
    bands: usize,
    min: i64,
    max: i64,
}

/// What precedes the gains in a write.
const WRITE_PREFIX: u8 = 0x02;

fn equalizer(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let info = ch.feature(EQUALIZER, 0, &[])?;
    if info.is_empty() {
        return Ok(Vec::new());
    }
    let bands = usize::from(at(&info, 0));
    let range = i64::from(at(&info, 1));
    // Either bound, when 0, is the range either way.
    let min = match i64::from(at(&info, 3)) {
        0 => -range,
        min => min,
    };
    let max = match i64::from(at(&info, 4)) {
        0 => range,
        max => max,
    };
    // Solaar's validator wants a range, of gains that fit a byte.
    if max <= min || max + 1 - min.min(0) > 256 {
        return Err(Error::Invalid(format!(
            "an equalizer range of {min} to {max}"
        )));
    }
    let mut keys = Vec::with_capacity(bands);
    for first in (0..bands).step_by(7) {
        let frequencies = ch.feature(EQUALIZER, 1, &[first as u8])?;
        for b in 0..7.min(bands - first) {
            let hz = word(&frequencies, 2 * b + 1);
            keys.push((json!(first + b), format!("{hz}Hz")));
        }
    }
    let spec = spec(
        "equalizer",
        "Equalizer",
        "Set equalizer levels.",
        Kind::MultiRange,
    )
    .keys(keys)
    .range(min, max, 1);
    Ok(vec![Setting::custom(
        "Equalizer",
        spec,
        Equalizer { bands, min, max },
    )])
}

impl Custom for Equalizer {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let reply = ch.feature(EQUALIZER, 2, &[0x00])?;
        let mut value = Vec::with_capacity(self.bands);
        for band in 0..self.bands {
            let gain = i64::from(at(&reply, band) as i8);
            if !(self.min..=self.max).contains(&gain) {
                return Err(Error::Invalid(format!(
                    "the device holds a gain of {gain} for band {band}, outside \
                     {} to {}",
                    self.min, self.max
                )));
            }
            value.push(json!([band, gain]));
        }
        Ok(Value::Array(value))
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let pairs = value
            .as_array()
            .filter(|pairs| pairs.len() == self.bands)
            .ok_or_else(|| invalid("equalizer", value))?;
        let mut data = vec![WRITE_PREFIX];
        for band in 0..self.bands {
            let gain = pairs
                .iter()
                .find_map(|pair| {
                    let pair = pair.as_array()?;
                    (pair.first()?.as_u64()? == band as u64).then(|| pair.get(1)?.as_i64())?
                })
                .filter(|gain| (self.min..=self.max).contains(gain))
                .ok_or_else(|| invalid("equalizer", value))?;
            data.push(gain as i8 as u8);
        }
        ch.feature(EQUALIZER, 3, &data)?;
        Ok(())
    }
}
