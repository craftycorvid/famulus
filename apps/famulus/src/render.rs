// SPDX-License-Identifier: GPL-3.0-or-later
//! The view's plain data as the Slint markup's structs, and models that
//! change only the rows that changed, so a battery event doesn't recreate a
//! row someone is dragging a slider on.

use crate::view::{Control, Header, Row};
use crate::{ControlKind, Detail, DeviceRowData, HeaderData, SettingRowData};
use famulus_model::{Battery, BatteryState, DeviceStatus};
use slint::{Color, Model, ModelRc, SharedString, VecModel};

pub fn row_data(row: &Row) -> SettingRowData {
    let mut data = SettingRowData {
        id: row.id.as_str().into(),
        label: row.label.as_str().into(),
        description: row.description.as_str().into(),
        enabled: row.enabled,
        pending: row.pending,
        error: row.error.as_deref().unwrap_or_default().into(),
        notes: strings(&row.notes),
        has_value: true,
        choice_index: -1,
        ..Default::default()
    };
    match &row.control {
        Control::Toggle(on) => {
            data.kind = ControlKind::Toggle;
            data.checked = on.unwrap_or(false);
            data.has_value = on.is_some();
        }
        Control::Choice { labels, index } => {
            data.kind = ControlKind::Choice;
            data.choices = strings(labels);
            data.choice_index = index.map_or(-1, |i| i as i32);
            data.has_value = index.is_some();
        }
        Control::Range {
            minimum,
            maximum,
            step,
            value,
            unit,
        } => {
            data.kind = ControlKind::Range;
            (data.minimum, data.maximum, data.step) =
                (*minimum as f32, *maximum as f32, *step as f32);
            // An unset slider rests at its minimum.
            data.value = value.unwrap_or(*minimum) as f32;
            data.has_value = value.is_some();
            data.unit = unit.as_str().into();
        }
        Control::Text(text) => {
            data.kind = ControlKind::Text;
            data.text = text.as_str().into();
        }
        Control::Action => data.kind = ControlKind::Action,
        Control::Summary { text, swatch } => {
            data.kind = ControlKind::Summary;
            data.text = text.as_str().into();
            if let Some(color) = swatch.as_deref().and_then(hex_color) {
                data.swatch = color;
                data.has_swatch = true;
            }
        }
    }
    data
}

pub fn device_row(device: &DeviceStatus, selected: bool) -> DeviceRowData {
    let mut data = DeviceRowData {
        id: device.info.id.as_str().into(),
        name: device.info.name.as_str().into(),
        online: device.online,
        selected,
        ..Default::default()
    };
    if let Some(battery) = &device.battery {
        battery_glyph(battery, |known, level, charging| {
            (data.battery_known, data.battery_level, data.charging) = (known, level, charging);
        });
        data.has_battery = true;
        data.battery_text = match battery.level {
            Some(level) => format!("{level}%"),
            None => battery.summary(),
        }
        .into();
    }
    data
}

pub fn header_data(header: &Header, device: Option<&DeviceStatus>) -> HeaderData {
    let mut data = HeaderData {
        name: header.name.as_str().into(),
        detail: header.detail.as_str().into(),
        online: header.online,
        battery_text: header.battery.as_deref().unwrap_or_default().into(),
        support: header.support.unwrap_or_default().into(),
        details: ModelRc::new(VecModel::from(
            header
                .details
                .iter()
                .map(|(label, value)| Detail {
                    label: label.as_str().into(),
                    value: value.as_str().into(),
                })
                .collect::<Vec<_>>(),
        )),
        ..Default::default()
    };
    if let Some(battery) = device.and_then(|d| d.battery.as_ref()) {
        data.has_battery = true;
        battery_glyph(battery, |known, level, charging| {
            (data.battery_known, data.battery_level, data.charging) = (known, level, charging);
        });
    }
    data
}

/// Brings `model` to `items`, keeping the rows that didn't change. `last` is
/// what was rendered before, compared as plain data. `fresh` rebuilds every
/// row, for another device's or tab's rows.
pub fn sync<V: Clone + PartialEq, T: Clone + 'static>(
    model: &VecModel<T>,
    last: &mut Vec<V>,
    items: Vec<V>,
    fresh: bool,
    data: impl Fn(&V) -> T,
) {
    if fresh || items.len() != model.row_count() || items.len() != last.len() {
        model.set_vec(items.iter().map(&data).collect::<Vec<_>>());
    } else {
        for (i, item) in items.iter().enumerate() {
            if last[i] != *item {
                model.set_row_data(i, data(item));
            }
        }
    }
    *last = items;
}

fn battery_glyph(battery: &Battery, set: impl FnOnce(bool, i32, bool)) {
    set(
        battery.level.is_some(),
        battery.level.map_or(0, i32::from),
        battery.state == BatteryState::Charging,
    );
}

fn strings(items: &[String]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .iter()
            .map(|s| SharedString::from(s.as_str()))
            .collect::<Vec<_>>(),
    ))
}

/// `#rrggbb` as a colour.
fn hex_color(text: &str) -> Option<Color> {
    let hex = text.strip_prefix('#').filter(|h| h.len() == 6)?;
    let channel = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    Some(Color::from_rgb_u8(channel(0)?, channel(2)?, channel(4)?))
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
