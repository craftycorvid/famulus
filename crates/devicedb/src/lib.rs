// SPDX-License-Identifier: GPL-3.0-or-later
//! Famulus's device definitions: TOML files under `devices/`, compiled by the
//! build script into the static tables here, so the daemon carries no TOML
//! parser and the definitions cost no heap until a device matches.
//!
//! The SteelSeries definitions are generated from rivalcfg by
//! `tools/rivalcfg-import`, and the Logitech ones ([`logitech`]) from Solaar by
//! `tools/solaar-import`; `build/compile.rs` describes the format and refuses a
//! definition that breaks it.

// The generated tables name this crate's types by its own name, so the same
// code serves the crate and its tests.
extern crate self as famulus_devicedb;

use famulus_model::{Choice, Persistence, SettingSpec};
pub use famulus_model::{Connection, Group, Kind, SupportLevel};
use serde_json::Value;
use std::fmt;

include!(concat!(env!("OUT_DIR"), "/tables.rs"));

pub mod logitech;

/// One definition file: the models it covers, how each connection is
/// reached, and the settings they share.
#[derive(Debug)]
pub struct Family {
    /// The file, relative to `devices/`.
    pub file: &'static str,
    /// What it was generated from (rivalcfg's device modules).
    pub sources: &'static [&'static str],
    pub models: &'static [Model],
    pub connections: &'static [ConnectionDef],
    pub settings: &'static [SettingDef],
}

/// A product, by the name people know it by.
#[derive(Debug)]
pub struct Model {
    /// The second part of its device id: `aerox-9-wireless`.
    pub key: &'static str,
    pub name: &'static str,
    pub support: SupportLevel,
    /// Its USB IDs, by connection.
    pub usb: &'static [(Connection, UsbId)],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UsbId {
    pub vendor: u16,
    pub product: u16,
}

/// How one of a family's connections is reached.
#[derive(Debug)]
pub struct ConnectionDef {
    pub connection: Connection,
    /// The HID interface number to open.
    pub interface: i32,
    /// The length of the report every write is answered with, where writes
    /// are answered (the 2.4 GHz connections).
    pub readback: Option<usize>,
    /// What stores the current settings in the device's flash.
    pub save: Request,
    pub battery: Option<BatteryRead>,
    pub firmware: Option<Request>,
}

/// A report to send, and the length of its answer where it has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub report: Report,
    pub command: &'static [u8],
    /// Pads the report (after its id) to this length; 0 for no padding.
    pub packet_length: usize,
    /// 0 when no answer is read.
    pub response_length: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryRead {
    pub request: Request,
    pub codec: BatteryCodec,
}

/// How a battery answer reads (rivalcfg's two `battery_level` lambdas).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryCodec {
    /// `steelseries.battery_v1`: level `((b[1] & 0x7F) - 1) * 5`, charging `b[1] & 0x80`.
    V1,
    /// `steelseries.battery_v2`: level `b[0]`, charging `b[2]`.
    V2,
}

/// The HID report type a request goes out as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Report {
    Output,
    Feature,
}

/// A setting, described once for every connection of its family.
#[derive(Debug)]
pub struct SettingDef {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub kind: Kind,
    pub group: Group,
    pub role: Option<&'static str>,
    pub unit: &'static str,
    /// Minimum, maximum and step: of the value, or of a gradient's duration.
    pub range: Option<(i64, i64, i64)>,
    /// The most presets, or gradient stops; 0 where it doesn't apply.
    pub max_items: i64,
    /// A colour that can be off (`null`).
    pub allow_off: bool,
    /// A choice's options, or what every button of a button map can do.
    pub choices: &'static [ChoiceDef],
    /// A button map's buttons.
    pub keys: &'static [KeyDef],
    /// The value the device starts with, as JSON.
    pub default: Option<&'static str>,
    pub report: Report,
    /// The command bytes, by connection: the only thing connections may
    /// disagree on.
    pub commands: &'static [(Connection, &'static [u8])],
    /// Bytes after the value.
    pub suffix: &'static [u8],
    /// Pads the report (after its id) to this length; 0 for no padding.
    pub packet_length: usize,
    pub codec: Codec,
}

#[derive(Debug)]
pub struct ChoiceDef {
    /// The value, as JSON.
    pub value: &'static str,
    pub label: &'static str,
    /// What the codec sends for it.
    pub bytes: &'static [u8],
    /// Other names rivalcfg accepts for it.
    pub aliases: &'static [&'static str],
}

/// One button of a button map.
#[derive(Debug)]
pub struct KeyDef {
    /// The key, as JSON.
    pub value: &'static str,
    pub label: &'static str,
    /// Where its field starts in the encoded value.
    pub offset: usize,
}

/// How a value becomes bytes: one variant per rivalcfg handler, with its
/// parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    /// `choice`: the chosen [`ChoiceDef`]'s bytes.
    Choice,
    /// `range`: the value's step, counted along `output` (start, stop, step),
    /// little-endian in `length` bytes.
    Range {
        output: (i64, i64, i64),
        length: usize,
    },
    /// `range_choice`: the output of the nearest input, in `length` bytes.
    RangeChoice {
        output: &'static [(i64, i64)],
        length: usize,
    },
    /// `multidpi_range`: a count, the selected preset, then each DPI as for
    /// [`Codec::Range`].
    MultiDpiRange {
        output: (i64, i64, i64),
        length: usize,
        first_preset: u8,
        count: DpiCount,
    },
    /// `multidpi_range_choice`: a count, the selected preset, then each DPI
    /// as for [`Codec::RangeChoice`].
    MultiDpiRangeChoice {
        output: &'static [(i64, i64)],
        length: usize,
        first_preset: u8,
    },
    /// `multidpi_range_choice_xy`: as [`Codec::MultiDpiRangeChoice`], with
    /// the same DPI for both axes.
    MultiDpiRangeChoiceXy {
        output: &'static [(i64, i64)],
        length: usize,
        first_preset: u8,
        xy: XyMapping,
    },
    /// `rgbcolor`: red, green, blue.
    RgbColor,
    /// `reactive_rgbcolor`: off, or on and a colour.
    ReactiveRgbColor,
    /// `rgbgradient`: a header, then the colour stops.
    RgbGradient(GradientHeader),
    /// `rgbgradientv2`: colour ramps between stops, padded, then the start
    /// colour, duration and stop count.
    RgbGradientV2 {
        color_field_length: usize,
        duration_length: usize,
        led_id: u8,
    },
    /// `buttons`: each button's choice at its offset, in fields of `field_length`.
    Buttons { field_length: usize },
    /// `none`: an action, with no value.
    NoValue,
}

/// How `multidpi_range` counts its presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DpiCount {
    /// The number of presets.
    Number,
    /// One bit per preset.
    Flag,
}

/// How `multidpi_range_choice_xy` lays out its axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XyMapping {
    /// x1 y1 x2 y2 …
    XyXy,
    /// x1 x2 … then y1 y2 …, each padded to the most presets.
    XxYy,
}

/// Where the fields of an `rgbgradient` header go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GradientHeader {
    pub header_length: usize,
    pub led_id_offsets: &'static [usize],
    pub duration_offset: usize,
    pub duration_length: usize,
    pub repeat_offset: usize,
    pub triggers_offset: usize,
    pub color_count_offset: usize,
    pub led_id: u8,
}

/// A model found by USB ID and interface, and how it's reached there.
#[derive(Debug, Clone, Copy)]
pub struct Match {
    pub family: &'static Family,
    pub model: &'static Model,
    pub connection: &'static ConnectionDef,
    pub usb: UsbId,
}

/// Every family this build knows.
/// The udev rules that let the logged-in user open the hidraw nodes of
/// every device in the definitions, and no other: one rule per USB ID, in
/// order, each named after its model. dist/linux/70-famulus.rules holds them.
pub fn udev_rules() -> String {
    let mut rules: Vec<(UsbId, String)> = families()
        .iter()
        .flat_map(|family| family.models)
        .flat_map(|model| {
            model
                .usb
                .iter()
                .map(|(over, usb)| (*usb, format!("{}, {}", model.name, over.label())))
        })
        .collect();
    let logitech = logitech::tables();
    let branded = |name: &str| {
        if name.starts_with("Logitech ") {
            name.to_string()
        } else {
            format!("Logitech {name}")
        }
    };
    rules.extend(logitech.receivers.iter().map(|r| (r.usb, branded(r.name))));
    rules.extend(
        logitech
            .devices
            .iter()
            .filter_map(|d| Some((d.usb?.0, branded(d.name)))),
    );
    rules.extend(logitech.wired.iter().map(|usb| {
        (
            *usb,
            "Logitech wired device, from Solaar's range".to_string(),
        )
    }));
    rules.sort_by_key(|(usb, _)| (usb.vendor, usb.product));
    let mut out = String::from(UDEV_HEADER);
    for (usb, name) in rules {
        out += &format!(
            "\n# {name}\nSUBSYSTEM==\"hidraw\", ATTRS{{idVendor}}==\"{:04x}\", \
             ATTRS{{idProduct}}==\"{:04x}\", TAG+=\"uaccess\"\n",
            usb.vendor, usb.product
        );
    }
    out
}

const UDEV_HEADER: &str = "\
# Famulus: lets the logged-in user open the hidraw nodes of the devices Famulus
# supports, and of no other device: one rule per USB ID.
#
# Generated from crates/devicedb's definitions; don't edit by hand. Regenerate with
#   cargo run -q -p famulus-devicedb --example udev-rules > dist/linux/70-famulus.rules
#
# To install by hand, until packages do it:
#   sudo cp dist/linux/70-famulus.rules /etc/udev/rules.d/
#   sudo udevadm control --reload && sudo udevadm trigger
";

pub fn families() -> &'static [Family] {
    FAMILIES
}

/// The model with this USB ID, if `interface` is the one its connection uses.
pub fn find(vendor: u16, product: u16, interface: i32) -> Option<Match> {
    find_in(FAMILIES, vendor, product, interface)
}

/// [`find`], in other tables (the tests' fixture).
pub fn find_in(
    families: &'static [Family],
    vendor: u16,
    product: u16,
    interface: i32,
) -> Option<Match> {
    let usb = UsbId { vendor, product };
    families.iter().find_map(|family| {
        let (model, over) = family.models.iter().find_map(|model| {
            let (over, _) = model.usb.iter().find(|(_, id)| *id == usb)?;
            Some((model, *over))
        })?;
        let connection = family
            .connection(over)
            .filter(|c| c.interface == interface)?;
        Some(Match {
            family,
            model,
            connection,
            usb,
        })
    })
}

impl Family {
    pub fn connection(&self, connection: Connection) -> Option<&'static ConnectionDef> {
        self.connections.iter().find(|c| c.connection == connection)
    }
}

impl SettingDef {
    /// The setting as the device core and clients see it: write-only, kept
    /// in flash, with its default.
    pub fn spec(&self) -> SettingSpec {
        // build/compile.rs builds the same spec to check the default against.
        let persistence = if self.kind == Kind::Action {
            Persistence::Volatile
        } else {
            Persistence::Flash
        };
        let mut spec = SettingSpec::new(self.id, self.label, self.kind, self.group)
            .description(self.description)
            .unit(self.unit)
            .write_only()
            .persistence(persistence);
        if let Some(role) = self.role {
            spec = spec.role(role);
        }
        if let Some((minimum, maximum, step)) = self.range {
            spec = spec.range(minimum, maximum, step);
        }
        if self.max_items > 0 {
            spec = spec.max_items(self.max_items);
        }
        if self.allow_off {
            spec = spec.allow_off();
        }
        let choices: Vec<Choice> = self
            .choices
            .iter()
            .map(|c| Choice(json(c.value), c.label.into()))
            .collect();
        if self.kind == Kind::ChoiceMap {
            spec = spec
                .keys(
                    self.keys
                        .iter()
                        .map(|k| (json(k.value), k.label.into()))
                        .collect(),
                )
                .key_choices(
                    self.keys
                        .iter()
                        .map(|k| (json(k.value), choices.clone()))
                        .collect(),
                );
        } else if !choices.is_empty() {
            spec = spec.choices(choices);
        }
        if let Some(default) = self.default {
            spec = spec.default_value(json(default));
        }
        spec
    }

    /// The command bytes over `connection`; empty for one it doesn't have.
    pub fn command(&self, connection: Connection) -> &'static [u8] {
        self.commands
            .iter()
            .find(|(c, _)| *c == connection)
            .map_or(&[], |(_, command)| command)
    }
}

impl fmt::Display for UsbId {
    /// `1038:185a`, as `lsusb` and udev write it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04x}:{:04x}", self.vendor, self.product)
    }
}

/// JSON the build script wrote and checked.
fn json(text: &str) -> Value {
    serde_json::from_str(text).expect("the build checked this JSON")
}
