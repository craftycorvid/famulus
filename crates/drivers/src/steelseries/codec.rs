// SPDX-License-Identifier: GPL-3.0-or-later
//! Values to reports, as rivalcfg's handlers make them.
//!
//! Ported from rivalcfg 4.17.0: `rivalcfg/handlers/*.py` (choice, range,
//! range_choice, multidpi_range, multidpi_range_choice,
//! multidpi_range_choice_xy, rgbcolor, reactive_rgbcolor, rgbgradient,
//! rgbgradientv2, buttons, none), `rivalcfg/helpers.py` and `Mouse._hid_write`
//! in `rivalcfg/mouse.py`. rivalcfg is by Fabien Loison and contributors,
//! under the WTFPL; its files carry no copyright line. The golden tests check
//! these against rivalcfg's own output, byte for byte.

use crate::DriverError;
use famulus_devicedb::{
    Codec, Connection, DpiCount, GradientHeader, Report, Request, SettingDef, XyMapping,
};
use famulus_hid::ReportType;
use serde_json::Value;

/// rivalcfg's gradient duration when none is given.
const DEFAULT_DURATION: i64 = 1000;
/// rivalcfg closes a gradient with its first colour at 100% when it has
/// fewer stops than this.
const SMOOTHING_LIMIT: usize = 14;
/// rgbgradientv2's longest duration.
const MAX_V2_DURATION: i64 = 30000;

/// The report for `value`, which the device core has already checked
/// against the setting's spec: report id 0, the command over `connection`,
/// the value's bytes and the suffix, padded to the packet length. A value
/// rivalcfg would refuse is refused here, with nothing sent.
pub fn encode(
    def: &SettingDef,
    connection: Connection,
    value: &Value,
) -> Result<(ReportType, Vec<u8>), DriverError> {
    let data = value_bytes(def, value).map_err(DriverError::Invalid)?;
    let mut report = vec![0];
    report.extend_from_slice(def.command(connection));
    report.extend(data);
    report.extend_from_slice(def.suffix);
    pad(&mut report, def.packet_length);
    Ok((report_type(def.report), report))
}

/// The report for a save, battery or firmware request.
pub fn request(request: &Request) -> (ReportType, Vec<u8>) {
    let mut report = vec![0];
    report.extend_from_slice(request.command);
    pad(&mut report, request.packet_length);
    (report_type(request.report), report)
}

pub(crate) fn report_type(report: Report) -> ReportType {
    match report {
        Report::Output => ReportType::Output,
        Report::Feature => ReportType::Feature,
    }
}

/// Pads what follows the report id to `packet_length`, as `_hid_write` does;
/// a longer report is left as it is.
fn pad(report: &mut Vec<u8>, packet_length: usize) {
    if packet_length > 0 && report.len() - 1 < packet_length {
        report.resize(packet_length + 1, 0);
    }
}

fn value_bytes(def: &SettingDef, value: &Value) -> Result<Vec<u8>, String> {
    match def.codec {
        Codec::Choice => choice(def, value).map(|c| c.bytes.to_vec()),
        Codec::Range { output, length } => {
            let n = integer(value)?;
            le(stepped(def, output, n)?, length)
        }
        Codec::RangeChoice { output, length } => le(nearest(output, integer(value)?)?, length),
        Codec::MultiDpiRange {
            output,
            length,
            first_preset,
            count,
        } => {
            let dpis = presets(def, value)?;
            let mut out = vec![preset_count(dpis.len(), count)?, first_preset];
            for dpi in dpis {
                out.extend(le(stepped(def, output, dpi)?, length)?);
            }
            Ok(out)
        }
        Codec::MultiDpiRangeChoice {
            output,
            length,
            first_preset,
        } => {
            let dpis = presets(def, value)?;
            let mut out = vec![preset_count(dpis.len(), DpiCount::Number)?, first_preset];
            for dpi in dpis {
                out.extend(le(nearest(output, dpi)?, length)?);
            }
            Ok(out)
        }
        Codec::MultiDpiRangeChoiceXy {
            output,
            length,
            first_preset,
            xy,
        } => {
            let dpis = presets(def, value)?;
            let mut out = vec![preset_count(dpis.len(), DpiCount::Number)?, first_preset];
            let axes: Vec<Vec<u8>> = dpis
                .iter()
                .map(|dpi| le(nearest(output, *dpi)?, length))
                .collect::<Result<_, _>>()?;
            match xy {
                XyMapping::XyXy => {
                    // The same DPI on both axes.
                    for axis in &axes {
                        out.extend(axis);
                        out.extend(axis);
                    }
                }
                XyMapping::XxYy => {
                    let most = usize::try_from(def.max_items).unwrap_or(0);
                    let blank = vec![0; length];
                    let padded: Vec<&Vec<u8>> = axes
                        .iter()
                        .chain(std::iter::repeat_n(&blank, most.saturating_sub(axes.len())))
                        .collect();
                    for axis in padded.iter().chain(padded.iter()) {
                        out.extend(*axis);
                    }
                }
            }
            Ok(out)
        }
        Codec::RgbColor => rgb(value).map(Vec::from),
        Codec::ReactiveRgbColor => match value {
            Value::Null => Ok(vec![0; 5]),
            _ => Ok([vec![0x01, 0x00], rgb(value)?.to_vec()].concat()),
        },
        Codec::RgbGradient(header) => rgbgradient(&header, value),
        Codec::RgbGradientV2 {
            color_field_length,
            duration_length,
            led_id,
        } => rgbgradient_v2(def, color_field_length, duration_length, led_id, value),
        Codec::Buttons { field_length } => buttons(def, field_length, value),
        Codec::NoValue => Ok(Vec::new()),
    }
}

fn integer(value: &Value) -> Result<i64, String> {
    value
        .as_i64()
        .ok_or_else(|| format!("expected an integer, not {value}"))
}

/// The setting's choice whose value is `value`.
fn choice(def: &SettingDef, value: &Value) -> Result<&'static famulus_devicedb::ChoiceDef, String> {
    def.choices
        .iter()
        .find(|c| serde_json::from_str::<Value>(c.value).ok().as_ref() == Some(value))
        .ok_or_else(|| format!("{value} isn't one of {}'s choices", def.id))
}

/// `number` in `size` little-endian bytes (`uint_to_little_endian_bytearray`).
fn le(number: i64, size: usize) -> Result<Vec<u8>, String> {
    let fits = size >= 8 || (0..1i64 << (8 * size)).contains(&number);
    if number < 0 || !fits {
        return Err(format!("{number} doesn't fit in {size} bytes"));
    }
    Ok((0..size).map(|i| (number >> (8 * i)) as u8).collect())
}

/// `process_range`: the input step `n` falls on (`matches_value_in_range`),
/// counted along the output range.
fn stepped(def: &SettingDef, output: (i64, i64, i64), n: i64) -> Result<i64, String> {
    let Some((start, stop, step)) = def.range else {
        return Err(format!("{} has no range", def.id));
    };
    let matched = if n <= start {
        start
    } else if n >= stop {
        stop
    } else {
        let delta = (n - start) % step;
        if delta == 0 {
            n
        } else if (delta as f64) < step as f64 / 2.0 {
            n - delta
        } else {
            n - delta + step
        }
    };
    let index = (matched - start) / step;
    let (out_start, out_stop, out_step) = output;
    let value = out_start + index * out_step;
    if (matched - start) % step != 0 || value > out_stop {
        return Err(format!("{n} isn't in {}'s range", def.id));
    }
    Ok(value)
}

/// `find_nearest_choice`: the output of the input nearest `n`; the lower one
/// on a tie.
fn nearest(output: &[(i64, i64)], n: i64) -> Result<i64, String> {
    let mut sorted: Vec<&(i64, i64)> = output.iter().collect();
    sorted.sort_by_key(|(input, _)| *input);
    let mut best: Option<(i64, i64)> = None;
    for (input, out) in sorted {
        let delta = (input - n).abs();
        if best.is_none_or(|(d, _)| delta < d) {
            best = Some((delta, *out));
        }
    }
    best.map(|(_, out)| out)
        .ok_or_else(|| "an empty DPI table".to_string())
}

fn presets(def: &SettingDef, value: &Value) -> Result<Vec<i64>, String> {
    let Value::Array(items) = value else {
        return Err(format!("expected a list of presets, not {value}"));
    };
    if items.is_empty() || items.len() as i64 > def.max_items {
        return Err(format!(
            "expected 1 to {} presets, not {}",
            def.max_items,
            items.len()
        ));
    }
    items.iter().map(integer).collect()
}

fn preset_count(count: usize, mode: DpiCount) -> Result<u8, String> {
    let count = u8::try_from(count).map_err(|_| "too many presets".to_string())?;
    Ok(match mode {
        DpiCount::Number => count,
        DpiCount::Flag => 0xFF >> (8 - count.min(8)),
    })
}

fn rgb(value: &Value) -> Result<[u8; 3], String> {
    let text = value.as_str().unwrap_or_default();
    let hex = text.strip_prefix('#').unwrap_or_default();
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("expected a colour as #rrggbb, not {value}"));
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|e| e.to_string());
    Ok([channel(0)?, channel(2)?, channel(4)?])
}

/// A gradient value as rivalcfg's handlers see it: whether it is one, its
/// duration, and its stops, closed with the first colour at 100% where
/// rivalcfg closes it (`_handle_rgbgradient_dict`).
struct Stops {
    is_gradient: bool,
    duration: i64,
    stops: Vec<(i64, [u8; 3])>,
}

fn stops(value: &Value) -> Result<Stops, String> {
    if value.is_string() {
        return Ok(Stops {
            is_gradient: false,
            duration: DEFAULT_DURATION,
            stops: vec![(0, rgb(value)?)],
        });
    }
    let duration = value
        .get("duration")
        .map(integer)
        .transpose()?
        .unwrap_or(DEFAULT_DURATION);
    let mut stops = Vec::new();
    for stop in value
        .get("stops")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("expected a colour or a gradient, not {value}"))?
    {
        let pair = stop.as_array().map(Vec::as_slice).unwrap_or_default();
        let [position, color] = pair else {
            return Err(format!("expected a [position, colour] stop, not {stop}"));
        };
        stops.push((integer(position)?, rgb(color)?));
    }
    let Some(&(_, first)) = stops.first() else {
        return Err("a gradient needs a colour".into());
    };
    if stops.len() < SMOOTHING_LIMIT && stops.last().is_some_and(|(p, _)| *p != 100) {
        stops.push((100, first));
    }
    Ok(Stops {
        is_gradient: true,
        duration,
        stops,
    })
}

/// `rgbgradient`: a header, then the first colour, then each stop's colour
/// and its distance from the last, in 255ths.
fn rgbgradient(header: &GradientHeader, value: &Value) -> Result<Vec<u8>, String> {
    let Stops {
        is_gradient,
        duration,
        stops,
    } = stops(value)?;
    if stops.len() > SMOOTHING_LIMIT {
        return Err(format!(
            "at most {SMOOTHING_LIMIT} stops, not {}",
            stops.len()
        ));
    }
    let triggers = 0u8;
    let repeat = u8::from(!is_gradient || triggers != 0);
    let mut out = vec![0u8; header.header_length];
    out[header.repeat_offset] = repeat;
    out[header.triggers_offset] = triggers;
    out[header.color_count_offset] = stops.len() as u8;
    for offset in header.led_id_offsets {
        out[*offset] = header.led_id;
    }
    for (i, byte) in le(duration, header.duration_length)?
        .into_iter()
        .enumerate()
    {
        out[header.duration_offset + i] = byte;
    }
    out.extend(stops[0].1);
    let mut last = 0;
    for (position, color) in &stops {
        // int(pos * 255 / 100)
        let real = ((position * 255) as f64 / 100.0) as i64;
        out.extend(color);
        out.push(
            u8::try_from(real - last).map_err(|_| format!("stops out of order at {position}%"))?,
        );
        last = real;
    }
    Ok(out)
}

/// `rgbgradientv2`: the LED, a fixed start, then for each stop after the
/// first a ramp per channel and the milliseconds since the last stop, padded
/// to the colour field; then the start colour split into nibbles, fixed
/// focal points, the stop count and the duration.
fn rgbgradient_v2(
    def: &SettingDef,
    color_field_length: usize,
    duration_length: usize,
    led_id: u8,
    value: &Value,
) -> Result<Vec<u8>, String> {
    let Stops {
        duration, stops, ..
    } = stops(value)?;
    let count = stops.len();
    if count as i64 > def.max_items {
        return Err(format!("at most {} stops, not {count}", def.max_items));
    }
    // int(gradient_length * 33.3)
    let minimum = (count as f64 * 33.3) as i64;
    if duration < minimum {
        return Err(format!(
            "{count} stops need at least {minimum} ms, not {duration} ms"
        ));
    }
    if duration > MAX_V2_DURATION {
        return Err(format!("at most {MAX_V2_DURATION} ms, not {duration} ms"));
    }
    let mut out = vec![led_id, 0x1D, 0x01, 0x02, 0x31, 0x51, 0xFF, 0xC8, 0x00];
    let (mut last, start) = stops[0];
    let mut old = start;
    for (index, (position, color)) in stops[1..].iter().enumerate() {
        if *position <= last {
            return Err(format!("stop {position}% comes after {last}%"));
        }
        // int((duration / 100) * (pos - last_real_pos))
        let time = (duration as f64 / 100.0 * (position - last) as f64) as i64;
        if time == 0 {
            return Err(format!(
                "stops {last}% and {position}% are 0 ms apart over {duration} ms"
            ));
        }
        last = *position;
        out.push(index as u8);
        out.push(0);
        for (channel, target) in color.iter().enumerate() {
            let diff = i64::from(*target) - i64::from(old[channel]);
            // int(diff / float(time) * 16) & 255
            let ramp = (diff as f64 / time as f64 * 16.0) as i64;
            old[channel] = *target;
            out.push((ramp & 0xFF) as u8);
        }
        out.push(0);
        out.extend(le(time, 2)?);
    }
    if out.len() < color_field_length {
        out.resize(color_field_length, 0);
    }
    for channel in start {
        let (high, low) = (channel >> 4, channel & 0x0F);
        out.push(low << 4);
        out.push(high);
    }
    out.extend([0xFF, 0x00]);
    out.extend(le(1500, 2)?);
    out.extend(le(650, 2)?);
    out.extend([0x00, 0x00, 0x00, 0x00, 0x01, 0x00]);
    out.extend(le(count as i64 - 1, 2)?);
    out.extend(le(duration, duration_length)?);
    Ok(out)
}

/// `buttons`: each button's choice at the button's offset.
fn buttons(def: &SettingDef, field_length: usize, value: &Value) -> Result<Vec<u8>, String> {
    let Value::Array(pairs) = value else {
        return Err(format!(
            "expected a list of [button, choice] pairs, not {value}"
        ));
    };
    let mut out = vec![0u8; def.keys.len() * field_length];
    for key in def.keys {
        let button: Value = serde_json::from_str(key.value).map_err(|e| e.to_string())?;
        let chosen = pairs
            .iter()
            .find(|pair| pair.get(0) == Some(&button))
            .and_then(|pair| pair.get(1))
            .ok_or_else(|| format!("{} isn't mapped", key.label))?;
        let bytes = choice(def, chosen)?.bytes;
        out[key.offset..key.offset + bytes.len()].copy_from_slice(bytes);
    }
    Ok(out)
}
