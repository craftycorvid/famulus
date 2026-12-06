// SPDX-License-Identifier: GPL-3.0-or-later
//! Gestures and gesture parameters.
//!
//! Ported from Solaar 1.1.20: logitech_receiver/settings_templates.py
//! (`Gesture2Gestures`, `Gesture2Params`, `_GESTURE2_GESTURES_LABELS`,
//! `_GESTURE2_PARAMS_LABELS`, `_GESTURE2_PARAMS_LABELS_SUB`), hidpp20.py
//! (`Gestures`, `Gesture`, `Param`, `SubParam`, `SUB_PARAM`),
//! hidpp20_constants.py (`GestureId`, `ParamId`), settings_validator.py
//! (`BitFieldWithOffsetAndMaskValidator`, `MultipleRangeValidator`) and
//! settings.py (`BitFieldWithOffsetAndMaskSetting`). Solaar: Copyright (C)
//! 2012-2013 Daniel Pavel, and contributors; GPL-2.0-or-later.

use super::super::channel::Channel;
use super::super::hidpp::Error;
use super::{Complex, Custom, Setting, at, invalid, item, on_off, spec};
use famulus_model::Kind;
use serde_json::{Value, json};

const GESTURE_2: u16 = 0x6501;

pub(super) const CLASSES: &[Complex] = &[
    Complex {
        class: "Gesture2Gestures",
        feature: GESTURE_2,
        min_version: 0,
        build: gestures,
    },
    Complex {
        class: "Gesture2Params",
        feature: GESTURE_2,
        min_version: 0,
        build: built_with_gestures,
    },
];

/// `GestureId`: each gesture's ID and name, and its label in
/// `_GESTURE2_GESTURES_LABELS`, where Solaar gives it one.
const GESTURES: &[(u8, &str, Option<&str>)] = &[
    (1, "TAP_1_FINGER", Some("Single tap")),
    (2, "TAP_2_FINGER", Some("Single tap with two fingers")),
    (3, "TAP_3_FINGER", Some("Single tap with three fingers")),
    (4, "CLICK_1_FINGER", None),
    (5, "CLICK_2_FINGER", None),
    (6, "CLICK_3_FINGER", None),
    (10, "DOUBLE_TAP_1_FINGER", Some("Double tap")),
    (
        11,
        "DOUBLE_TAP_2_FINGER",
        Some("Double tap with two fingers"),
    ),
    (
        12,
        "DOUBLE_TAP_3_FINGER",
        Some("Double tap with three fingers"),
    ),
    (20, "TRACK_1_FINGER", None),
    (21, "TRACKING_ACCELERATION", None),
    (30, "TAP_DRAG_1_FINGER", Some("Tap and drag")),
    (
        31,
        "TAP_DRAG_2_FINGER",
        Some("Tap and drag with two fingers"),
    ),
    (32, "DRAG_3_FINGER", Some("Tap and drag with three fingers")),
    (33, "TAP_GESTURES", None),
    (
        34,
        "FN_CLICK_GESTURE_SUPPRESSION",
        Some("Suppress tap and edge gestures"),
    ),
    (40, "SCROLL_1_FINGER", Some("Scroll with one finger")),
    (41, "SCROLL_2_FINGER", Some("Scroll with two fingers")),
    (
        42,
        "SCROLL_2_FINGER_HORIZONTAL",
        Some("Scroll horizontally with two fingers"),
    ),
    (
        43,
        "SCROLL_2_FINGER_VERTICAL",
        Some("Scroll vertically with two fingers"),
    ),
    (
        44,
        "SCROLL_2_FINGER_STATELESS",
        Some("Scroll with two fingers"),
    ),
    (45, "NATURAL_SCROLLING", Some("Natural scrolling")),
    (46, "THUMBWHEEL", Some("Thumbwheel")),
    (48, "V_SCROLL_INTERTIA", None),
    (49, "V_SCROLL_BALLISTICS", None),
    (50, "SWIPE_2_FINGER_HORIZONTAL", None),
    (51, "SWIPE_3_FINGER_HORIZONTAL", None),
    (52, "SWIPE_4_FINGER_HORIZONTAL", None),
    (53, "SWIPE_3_FINGER_VERTICAL", None),
    (54, "SWIPE_4_FINGER_VERTICAL", None),
    (60, "LEFT_EDGE_SWIPE_1_FINGER", None),
    (61, "RIGHT_EDGE_SWIPE_1_FINGER", None),
    (62, "BOTTOM_EDGE_SWIPE_1_FINGER", None),
    (
        63,
        "TOP_EDGE_SWIPE_1_FINGER",
        Some("Swipe from the top edge"),
    ),
    (
        64,
        "LEFT_EDGE_SWIPE_1_FINGER_2",
        Some("Swipe from the left edge"),
    ),
    (
        65,
        "RIGHT_EDGE_SWIPE_1_FINGER_2",
        Some("Swipe from the right edge"),
    ),
    (
        66,
        "BOTTOM_EDGE_SWIPE_1_FINGER_2",
        Some("Swipe from the bottom edge"),
    ),
    (
        67,
        "TOP_EDGE_SWIPE_1_FINGER_2",
        Some("Swipe from the top edge"),
    ),
    (
        70,
        "LEFT_EDGE_SWIPE_2_FINGER",
        Some("Swipe two fingers from the left edge"),
    ),
    (
        71,
        "RIGHT_EDGE_SWIPE_2_FINGER",
        Some("Swipe two fingers from the right edge"),
    ),
    (
        72,
        "BottomEdgeSwipe2Finger",
        Some("Swipe two fingers from the bottom edge"),
    ),
    (
        73,
        "TOP_EDGE_SWIPE_2_FINGER",
        Some("Swipe two fingers from the top edge"),
    ),
    (80, "ZOOM_2_FINGER", Some("Zoom with two fingers.")),
    (81, "ZOOM_2_FINGER_PINCH", Some("Pinch to zoom out.")),
    (82, "ZOOM_2_FINGER_SPREAD", Some("Spread to zoom in.")),
    (83, "ZOOM_3_FINGER", Some("Zoom with three fingers.")),
    (84, "ZOOM_2_FINGER_STATELESS", Some("Zoom with two fingers")),
    (85, "TWO_FINGERS_PRESENT", None),
    (87, "ROTATE_2_FINGER", None),
    (90, "FINGER_1", None),
    (91, "FINGER_2", None),
    (92, "FINGER_3", None),
    (93, "FINGER_4", None),
    (94, "FINGER_5", None),
    (95, "FINGER_6", None),
    (96, "FINGER_7", None),
    (97, "FINGER_8", None),
    (98, "FINGER_9", None),
    (99, "FINGER_10", None),
    (100, "DEVICE_SPECIFIC_RAW_DATA", None),
];

/// A gesture's label: Solaar's, or else its name as a phrase, where Solaar
/// shows the bare number. `None` for a gesture Solaar doesn't know.
fn gesture_label(id: u8) -> Option<String> {
    let (_, name, label) = GESTURES.iter().find(|g| g.0 == id)?;
    Some(label.map_or_else(|| phrase(name), str::to_string))
}

/// `CLICK_1_FINGER` as "Click 1 finger", as Python's `capitalize` has it.
fn phrase(name: &str) -> String {
    let lower = name.replace('_', " ").to_lowercase();
    let mut chars = lower.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// `ParamId.EXTRA_CAPABILITIES`: a parameter with nothing to set.
const EXTRA_CAPABILITIES: u8 = 1;

/// A `ParamId` with sub-items (`SUB_PARAM`): its name in the setting's ID,
/// its label and tooltip, and its sub-items' names and labels, which share a
/// size and a range.
struct Param {
    id: u8,
    name: &'static str,
    label: &'static str,
    tooltip: Option<&'static str>,
    subs: &'static [(&'static str, &'static str)],
    size: usize,
    min: i64,
    max: i64,
}

const ZONE: &[(&str, &str)] = &[
    ("left", "Left"),
    ("bottom", "Bottom"),
    ("width", "Width"),
    ("height", "Height"),
];

const PARAMS: &[Param] = &[
    Param {
        id: 2,
        name: "pixel-zone",
        label: "Pixel zone",
        tooltip: None,
        subs: ZONE,
        size: 2,
        min: 0x0000,
        max: 0xFFFF,
    },
    Param {
        id: 3,
        name: "ratio-zone",
        label: "Ratio zone",
        tooltip: None,
        subs: ZONE,
        size: 1,
        min: 0x00,
        max: 0xFF,
    },
    Param {
        id: 4,
        name: "scale-factor",
        label: "Scale factor",
        tooltip: Some("Sets the cursor speed."),
        subs: &[("scale", "Scale")],
        size: 2,
        min: 0x002E,
        max: 0x01FF,
    },
];

/// A gesture the device has: its ID and label, and its index among those
/// that can be enabled, if it can be.
struct Gesture {
    id: u8,
    label: String,
    index: Option<usize>,
}

/// What the device's gesture fields give: its gestures, and its parameters
/// with their indexes.
#[derive(Default)]
struct Fields {
    gestures: Vec<Gesture>,
    params: Vec<(u8, usize)>,
}

/// `Gestures.__init__`: the fields, eight a request, up to the end. A
/// gesture or parameter Solaar doesn't know fails it, as do too few bytes
/// for a field. Solaar keeps them by ID: one given twice keeps its first
/// place, and its last index.
fn read_fields(ch: &mut dyn Channel) -> Result<Fields, Error> {
    let mut fields = Fields::default();
    let (mut next_gesture, mut next_param) = (0, 0);
    let mut index: u16 = 0;
    'fields: loop {
        let data = ch.feature(GESTURE_2, 0, &index.to_be_bytes())?;
        if data.is_empty() {
            break;
        }
        for offset in 0..8 {
            let (Some(&high), Some(&low)) = (data.get(offset * 2), data.get(offset * 2 + 1)) else {
                return Err(Error::Invalid(format!(
                    "gesture field {index} is cut short"
                )));
            };
            if high == 0x01 {
                break 'fields;
            }
            if high & 0x80 != 0 {
                let label = gesture_label(low).ok_or_else(|| {
                    Error::Invalid(format!("gesture {low} isn't one Solaar knows"))
                })?;
                // It can be enabled, or is by default.
                let enable = high & 0x21 != 0;
                let index = enable.then_some(next_gesture);
                next_gesture += usize::from(enable);
                match fields.gestures.iter_mut().find(|g| g.id == low) {
                    Some(gesture) => gesture.index = index,
                    None => fields.gestures.push(Gesture {
                        id: low,
                        label,
                        index,
                    }),
                }
            } else if matches!(high & 0xF0, 0x20 | 0x30) {
                if low != EXTRA_CAPABILITIES && !PARAMS.iter().any(|p| p.id == low) {
                    return Err(Error::Invalid(format!(
                        "gesture parameter {low} isn't one Solaar knows"
                    )));
                }
                match fields.params.iter_mut().find(|p| p.0 == low) {
                    Some(param) => param.1 = next_param,
                    None => fields.params.push((low, next_param)),
                }
                next_param += 1;
            }
            // A spec, a grouping, or a field Solaar doesn't know: nothing
            // to build.
            index = index
                .checked_add(1)
                .ok_or_else(|| Error::Invalid("too many gesture fields".into()))?;
        }
    }
    Ok(fields)
}

const PARAMS_TEXT: &str = "Change numerical parameters of a mouse/touchpad.";

/// `Gesture2Gestures` and `Gesture2Params`, from one read of the fields:
/// the gestures that can be enabled, then a setting for each parameter with
/// sub-items.
fn gestures(ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    let fields = read_fields(ch)?;
    let mut built = Vec::new();
    let options: Vec<&Gesture> = fields
        .gestures
        .iter()
        .filter(|g| g.index.is_some())
        .collect();
    if !options.is_empty() {
        let spec = spec(
            "gesture2-gestures",
            "Gestures",
            "Tweak the mouse/touchpad behaviour.",
            Kind::ChoiceMap,
        )
        .keys(
            options
                .iter()
                .map(|g| (json!(g.id), g.label.clone()))
                .collect(),
        )
        .choices(on_off());
        let options = options
            .iter()
            .filter_map(|g| Some((g.id, g.index?)))
            .collect();
        built.push(Setting::custom(
            "Gesture2Gestures",
            spec,
            Enabled { options },
        ));
    }
    for &(id, index) in &fields.params {
        // Extra capabilities have nothing to set.
        let Some(param) = PARAMS.iter().find(|p| p.id == id) else {
            continue;
        };
        let name = format!("gesture2-params-{}", param.name);
        let spec = spec(
            &name,
            param.label,
            param.tooltip.unwrap_or(PARAMS_TEXT),
            Kind::MultiRange,
        )
        .keys(
            param
                .subs
                .iter()
                .map(|(sub, label)| (json!(sub), (*label).to_string()))
                .collect(),
        )
        .range(param.min, param.max, 1);
        built.push(Setting::custom(
            "Gesture2Params",
            spec,
            Parameter { name, param, index },
        ));
    }
    Ok(built)
}

/// Built with `Gesture2Gestures`, from the same read.
fn built_with_gestures(_ch: &mut dyn Channel, _host: &str) -> Result<Vec<Setting>, Error> {
    Ok(Vec::new())
}

/// `Gesture2Gestures`: each gesture that can be enabled, as a bit of the
/// byte at its index's offset (`BitFieldWithOffsetAndMaskValidator`).
struct Enabled {
    options: Vec<(u8, usize)>,
}

impl Enabled {
    /// The offsets of the gestures' bits, in the order Solaar asks for them,
    /// each with the mask of its gestures' bits.
    fn offsets(&self) -> Vec<(usize, u8)> {
        let mut offsets: Vec<(usize, u8)> = Vec::new();
        for &(_, index) in &self.options {
            let bit = 1 << (index % 8);
            match offsets.iter_mut().find(|(o, _)| *o == index / 8) {
                Some(offset) => offset.1 |= bit,
                None => offsets.push((index / 8, bit)),
            }
        }
        offsets
    }
}

fn offset_byte(offset: usize) -> Result<u8, Error> {
    u8::try_from(offset).map_err(|_| Error::Invalid(format!("gesture offset {offset}")))
}

impl Custom for Enabled {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let mut bytes = Vec::new();
        for (offset, mask) in self.offsets() {
            let reply = ch.feature(GESTURE_2, 1, &[offset_byte(offset)?, 0x01, mask])?;
            bytes.push((offset, at(&reply, 0)));
        }
        Ok(self
            .options
            .iter()
            .map(|&(id, index)| {
                let byte = bytes
                    .iter()
                    .find(|(o, _)| *o == index / 8)
                    .map_or(0, |b| b.1);
                json!([id, byte & (1 << (index % 8)) != 0])
            })
            .collect())
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let mut writes = Vec::new();
        for (offset, mask) in self.offsets() {
            let mut bits = 0u8;
            for &(id, index) in self.options.iter().filter(|o| o.1 / 8 == offset) {
                let on = item(value, &json!(id))
                    .and_then(Value::as_bool)
                    .ok_or_else(|| invalid("gesture2-gestures", value))?;
                if on {
                    bits |= 1 << (index % 8);
                }
            }
            writes.push([offset_byte(offset)?, 0x01, mask, bits]);
        }
        for data in writes {
            ch.feature(GESTURE_2, 2, &data)?;
        }
        Ok(())
    }
}

/// `Gesture2Params`, one parameter of it: read and written by its own index,
/// as Solaar's `Param` does.
struct Parameter {
    name: String,
    param: &'static Param,
    index: usize,
}

impl Parameter {
    fn index(&self) -> Result<u8, Error> {
        u8::try_from(self.index)
            .map_err(|_| Error::Invalid(format!("gesture parameter {}", self.index)))
    }
}

impl Custom for Parameter {
    fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        let reply = ch.feature(GESTURE_2, 7, &[self.index()?, 0xFF])?;
        if reply.is_empty() {
            return Err(Error::Invalid(format!("no value for {}", self.name)));
        }
        let size = self.param.size;
        Ok(self
            .param
            .subs
            .iter()
            .enumerate()
            .map(|(i, (sub, _))| {
                let start = i * size;
                let value =
                    (start..start + size).fold(0i64, |n, b| (n << 8) | i64::from(at(&reply, b)));
                json!([sub, value])
            })
            .collect())
    }

    fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let param = self.param;
        let mut data = vec![self.index()?];
        for (sub, _) in param.subs {
            let item = item(value, &json!(sub))
                .and_then(Value::as_i64)
                .filter(|v| (param.min..=param.max).contains(v))
                .ok_or_else(|| invalid(&self.name, value))?;
            data.extend_from_slice(&item.to_be_bytes()[8 - param.size..]);
        }
        data.push(0xFF);
        ch.feature(GESTURE_2, 8, &data).map(drop)
    }
}
