// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings Solaar builds from a table row: a toggle, a choice or a
//! range, read and written through one feature's functions or one HID++
//! 1.0 register.
//!
//! Ported from Solaar 1.1.20: logitech_receiver/settings_templates.py (the
//! classes below, and their `rw_class` and `validator_class` quirks),
//! settings_validator.py (`BooleanValidator`, `ChoicesValidator`,
//! `RangeValidator`) and settings.py (`Setting.read`, `Setting.write`,
//! `FeatureRW`, `RegisterRW`). Solaar: Copyright (C) 2012-2013 Daniel Pavel,
//! and contributors; GPL-2.0-or-later.

use super::super::channel::Channel;
use super::super::hidpp::Error;
use super::at;
use serde_json::Value;

/// One of Solaar's simple setting classes.
pub(super) struct Row {
    pub class: &'static str,
    pub name: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub at: At,
    pub codec: Codec,
    pub quirk: Quirk,
}

/// Where a setting lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum At {
    /// A feature's functions: the one that reads it (`None`: it can't be
    /// read), and the one that writes it; and the feature's version it
    /// needs.
    Feature {
        id: u16,
        read: Option<u8>,
        write: u8,
        version: u8,
    },
    /// A HID++ 1.0 register.
    Register(u8),
}

/// How its value is laid out in the device's bytes.
pub(super) enum Codec {
    /// `BooleanValidator`: on and off under a mask, after `skip` bytes of
    /// the reply, written after `prefix`.
    Toggle {
        on: &'static [u8],
        off: &'static [u8],
        mask: &'static [u8],
        skip: usize,
        prefix: &'static [u8],
    },
    /// `ChoicesValidator`: one of `choices`, in `bytes` bytes.
    Choice {
        choices: &'static [(i64, &'static str)],
        bytes: usize,
    },
    /// `RangeValidator`: `min..=max` in `bytes` bytes.
    Range {
        min: i64,
        max: i64,
        bytes: usize,
        skip: usize,
        prefix: &'static [u8],
    },
}

/// A class's own reading and writing, where Solaar gives it one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Quirk {
    None,
    /// `SmartShift`: freespinning reads as the lowest speed, and a write
    /// sets the mode byte to 0, with 50 or more for always ratcheted.
    SmartShift,
    /// `ScrollRatchetTorque`: built only if the device can tune its torque,
    /// and written with its ratchet's current choice.
    Torque,
    /// `K375sFnSwap`: every request names the current host.
    CurrentHost,
    /// `FeatureRW`'s suffix: bytes sent after the value (`Backlight3`).
    Suffix(&'static [u8]),
}

const SMART_SHIFT: u16 = 0x2110;
const SMART_SHIFT_ENHANCED: u16 = 0x2111;
const HOSTS_INFO: u16 = 0x1815;

const fn toggle(on: &'static [u8], mask: &'static [u8]) -> Codec {
    Codec::Toggle {
        on,
        off: &[0x00],
        mask,
        skip: 0,
        prefix: &[],
    }
}

/// A toggle that's 1 for on and 0 for off, in the reply's first byte.
const ONE_ZERO: Codec = toggle(&[0x01], &[0xFF]);

const FN_SWAP_LABEL: &str = "Swap Fx function";
const FN_SWAP: &str = "When set, the F1..F12 keys will activate their special function, \
    and you must hold the FN key to activate their standard function.\n\nWhen unset, the \
    F1..F12 keys will activate their standard function, and you must hold the FN key to \
    activate their special function.";
const HIGH_RESOLUTION: &str = "High-sensitivity mode for vertical scroll with the wheel. \
    Set to ignore if scrolling is abnormally fast or slow";

const RATCHET_CHOICES: &[(i64, &str)] = &[(1, "Freespinning"), (2, "Ratcheted")];
const RATCHET_LABEL: &str = "Scroll Wheel Ratcheted";
const RATCHET: &str =
    "Switch the mouse wheel between speed-controlled ratcheting and always freespin.";
const SMART_SHIFT_LABEL: &str = "Scroll Wheel Ratchet Speed";
const SMART_SHIFT_TEXT: &str = "Use the mouse wheel speed to switch between ratcheted and \
    freespinning. The mouse wheel is always ratcheted at 50.";
const SMART_SHIFT_RANGE: Codec = Codec::Range {
    min: 1,
    max: 50,
    bytes: 1,
    skip: 0,
    prefix: &[],
};

const fn feature(id: u16, read: u8, write: u8) -> At {
    At::Feature {
        id,
        read: Some(read),
        write,
        version: 0,
    }
}

/// `RegisterDpi`'s choices: 0x81 to 0x8F, as 100 to 1500 DPI.
const DPI_OLD: &[(i64, &str)] = &[
    (0x81, "100"),
    (0x82, "200"),
    (0x83, "300"),
    (0x84, "400"),
    (0x85, "500"),
    (0x86, "600"),
    (0x87, "700"),
    (0x88, "800"),
    (0x89, "900"),
    (0x8A, "1000"),
    (0x8B, "1100"),
    (0x8C, "1200"),
    (0x8D, "1300"),
    (0x8E, "1400"),
    (0x8F, "1500"),
];

/// The rows, in Solaar's order.
pub(super) const ROWS: &[Row] = &[
    Row {
        class: "RegisterHandDetection",
        name: "hand-detection",
        label: "Hand Detection",
        description: "Turn on illumination when the hands hover over the keyboard.",
        at: At::Register(0x01),
        codec: Codec::Toggle {
            on: &[0x00, 0x00, 0x00],
            off: &[0x00, 0x00, 0x30],
            mask: &[0x00, 0x00, 0xFF],
            skip: 0,
            prefix: &[],
        },
        quirk: Quirk::None,
    },
    Row {
        class: "RegisterSmoothScroll",
        name: "smooth-scroll",
        label: "Scroll Wheel Smooth Scrolling",
        description: "High-sensitivity mode for vertical scroll with the wheel.",
        at: At::Register(0x01),
        codec: toggle(&[0x40], &[0x40]),
        quirk: Quirk::None,
    },
    Row {
        class: "RegisterSideScroll",
        name: "side-scroll",
        label: "Side Scrolling",
        description: "When disabled, pushing the wheel sideways sends custom button events \
            instead of the standard side-scrolling events.",
        at: At::Register(0x01),
        codec: toggle(&[0x02], &[0x02]),
        quirk: Quirk::None,
    },
    Row {
        class: "RegisterDpi",
        name: "dpi-old",
        label: "Sensitivity (DPI - older mice)",
        description: "Mouse movement sensitivity",
        at: At::Register(0x63),
        codec: Codec::Choice {
            choices: DPI_OLD,
            bytes: 1,
        },
        quirk: Quirk::None,
    },
    Row {
        class: "RegisterFnSwap",
        name: "fn-swap",
        label: FN_SWAP_LABEL,
        description: FN_SWAP,
        at: At::Register(0x09),
        codec: Codec::Toggle {
            on: &[0x00, 0x01],
            off: &[0x00, 0x00],
            mask: &[0x00, 0x01],
            skip: 0,
            prefix: &[],
        },
        quirk: Quirk::None,
    },
    Row {
        class: "HiResScroll",
        name: "hi-res-scroll",
        label: "Scroll Wheel High Resolution",
        description: HIGH_RESOLUTION,
        at: feature(0x2120, 0, 1),
        codec: ONE_ZERO,
        quirk: Quirk::None,
    },
    Row {
        class: "LowresMode",
        name: "lowres-scroll-mode",
        label: "Scroll Wheel Diversion",
        description: "Make scroll wheel send LOWRES_WHEEL HID++ notifications (which \
            trigger Solaar rules but are otherwise ignored).",
        at: feature(0x2130, 0, 1),
        codec: ONE_ZERO,
        quirk: Quirk::None,
    },
    Row {
        class: "HiresSmoothInvert",
        name: "hires-smooth-invert",
        label: "Scroll Wheel Direction",
        description: "Invert direction for vertical scroll with wheel.",
        at: feature(0x2121, 1, 2),
        codec: toggle(&[0x04], &[0x04]),
        quirk: Quirk::None,
    },
    Row {
        class: "HiresSmoothResolution",
        name: "hires-smooth-resolution",
        label: "Scroll Wheel Resolution",
        description: HIGH_RESOLUTION,
        at: feature(0x2121, 1, 2),
        codec: toggle(&[0x02], &[0x02]),
        quirk: Quirk::None,
    },
    Row {
        class: "HiresMode",
        name: "hires-scroll-mode",
        label: "Scroll Wheel Diversion",
        description: "Make scroll wheel send HIRES_WHEEL HID++ notifications (which \
            trigger Solaar rules but are otherwise ignored).",
        at: feature(0x2121, 1, 2),
        codec: toggle(&[0x01], &[0x01]),
        quirk: Quirk::None,
    },
    Row {
        class: "ScrollRatchet",
        name: "scroll-ratchet",
        label: RATCHET_LABEL,
        description: RATCHET,
        at: feature(SMART_SHIFT, 0, 1),
        codec: Codec::Choice {
            choices: RATCHET_CHOICES,
            bytes: 1,
        },
        quirk: Quirk::None,
    },
    Row {
        class: "ScrollRatchetTorque",
        name: "scroll-ratchet-torque",
        label: "Scroll Wheel Ratchet Torque",
        description: "Change the torque needed to overcome the ratchet.",
        at: feature(SMART_SHIFT_ENHANCED, 1, 2),
        codec: Codec::Range {
            min: 1,
            max: 100,
            bytes: 1,
            skip: 2,
            // Don't change the mode or disengage: but see Quirk::Torque.
            prefix: &[0x00, 0x00],
        },
        quirk: Quirk::Torque,
    },
    Row {
        class: "SmartShift",
        name: "smart-shift",
        label: SMART_SHIFT_LABEL,
        description: SMART_SHIFT_TEXT,
        at: feature(SMART_SHIFT, 0, 1),
        codec: SMART_SHIFT_RANGE,
        quirk: Quirk::SmartShift,
    },
    Row {
        class: "ScrollRatchetEnhanced",
        name: "scroll-ratchet",
        label: RATCHET_LABEL,
        description: RATCHET,
        at: feature(SMART_SHIFT_ENHANCED, 1, 2),
        codec: Codec::Choice {
            choices: RATCHET_CHOICES,
            bytes: 1,
        },
        quirk: Quirk::None,
    },
    Row {
        class: "SmartShiftEnhanced",
        name: "smart-shift",
        label: SMART_SHIFT_LABEL,
        description: SMART_SHIFT_TEXT,
        at: feature(SMART_SHIFT_ENHANCED, 1, 2),
        codec: SMART_SHIFT_RANGE,
        quirk: Quirk::SmartShift,
    },
    Row {
        class: "ThumbInvert",
        name: "thumb-scroll-invert",
        label: "Thumb Wheel Direction",
        description: "Invert thumb wheel scroll direction.",
        at: feature(0x2150, 1, 2),
        codec: Codec::Toggle {
            on: &[0x00, 0x01],
            off: &[0x00, 0x00],
            mask: &[0x00, 0x01],
            skip: 0,
            prefix: &[],
        },
        quirk: Quirk::None,
    },
    Row {
        class: "ThumbMode",
        name: "thumb-scroll-mode",
        label: "Thumb Wheel Diversion",
        description: "Make thumb wheel send THUMB_WHEEL HID++ notifications (which trigger \
            Solaar rules but are otherwise ignored).",
        at: feature(0x2150, 1, 2),
        codec: Codec::Toggle {
            on: &[0x01, 0x00],
            off: &[0x00, 0x00],
            mask: &[0x01, 0x00],
            skip: 0,
            prefix: &[],
        },
        quirk: Quirk::None,
    },
    Row {
        class: "PointerSpeed",
        name: "pointer_speed",
        label: "Sensitivity (Pointer Speed)",
        description: "Speed multiplier for mouse (256 is normal multiplier).",
        at: feature(0x2205, 0, 1),
        codec: Codec::Range {
            min: 0x002E,
            max: 0x01FF,
            bytes: 2,
            skip: 0,
            prefix: &[],
        },
        quirk: Quirk::None,
    },
    Row {
        class: "FnSwap",
        name: "fn-swap",
        label: FN_SWAP_LABEL,
        description: FN_SWAP,
        at: feature(0x40A0, 0, 1),
        codec: ONE_ZERO,
        quirk: Quirk::None,
    },
    Row {
        class: "NewFnSwap",
        name: "fn-swap",
        label: FN_SWAP_LABEL,
        description: FN_SWAP,
        at: feature(0x40A2, 0, 1),
        codec: ONE_ZERO,
        quirk: Quirk::None,
    },
    Row {
        class: "K375sFnSwap",
        name: "fn-swap",
        label: FN_SWAP_LABEL,
        description: FN_SWAP,
        at: feature(0x40A3, 0, 1),
        codec: Codec::Toggle {
            on: &[0x01],
            off: &[0x00],
            mask: &[0xFF],
            skip: 1,
            prefix: &[],
        },
        quirk: Quirk::CurrentHost,
    },
    Row {
        class: "CrownSmooth",
        name: "crown-smooth",
        label: "Crown smooth scroll",
        description: "Set crown smooth scroll",
        at: feature(0x4600, 1, 2),
        codec: Codec::Toggle {
            on: &[0x01],
            off: &[0x02],
            mask: &[0xFF],
            skip: 1,
            prefix: &[0x00],
        },
        quirk: Quirk::None,
    },
    Row {
        class: "MRKeyLED",
        name: "mr-key-led",
        label: "MR-Key LED",
        description: "Control the MR-Key LED. May need Onboard Profiles set to Disable to be \
            effective. May need G Keys diverted to be effective.",
        // Solaar can't read it, and assumes it's off.
        at: At::Feature {
            id: 0x8030,
            read: None,
            write: 0,
            version: 0,
        },
        codec: ONE_ZERO,
        quirk: Quirk::None,
    },
    Row {
        class: "DualPlatform",
        name: "multiplatform",
        label: "Set OS",
        description: "Change keys to match OS.",
        at: feature(0x4530, 0, 2),
        codec: Codec::Choice {
            choices: &[(0x00, "iOS, MacOS"), (0x01, "Android, Windows")],
            bytes: 1,
        },
        quirk: Quirk::None,
    },
    Row {
        class: "LEDControl",
        name: "led_control",
        label: "LED Control",
        description: "Allow Solaar to control LED zones.",
        at: feature(0x8070, 7, 8),
        codec: ONE_ZERO,
        quirk: Quirk::None,
    },
    Row {
        class: "Backlight3",
        name: "backlight-timed",
        label: "Backlight (Seconds)",
        description: "Set illumination time for keyboard.",
        at: feature(0x1983, 1, 2),
        codec: Codec::Range {
            min: 0,
            max: 1000,
            bytes: 2,
            skip: 0,
            prefix: &[],
        },
        quirk: Quirk::Suffix(&[0x09]),
    },
    Row {
        class: "Sidetone",
        name: "sidetone",
        label: "Sidetone",
        description: "Set sidetone level.",
        at: feature(0x8300, 0, 1),
        codec: Codec::Range {
            min: 0,
            max: 100,
            bytes: 1,
            skip: 0,
            prefix: &[],
        },
        quirk: Quirk::None,
    },
    Row {
        class: "ADCPower",
        name: "adc_power_management",
        label: "Power Management",
        description: "Power off in minutes (0 for never).",
        // Version 1's documentation doesn't mention it.
        at: At::Feature {
            id: 0x1F20,
            read: Some(1),
            write: 2,
            version: 2,
        },
        codec: Codec::Range {
            min: 0,
            max: 0xFF,
            bytes: 1,
            skip: 0,
            prefix: &[],
        },
        quirk: Quirk::None,
    },
];

/// The row for Solaar class `class`.
pub(super) fn row(class: &str) -> Option<&'static Row> {
    ROWS.iter().find(|r| r.class == class)
}

/// The HID++ 1.0 register setting a descriptor names `name`.
pub(super) fn register_row(name: &str) -> Option<&'static Row> {
    ROWS.iter()
        .find(|r| r.name == name && matches!(r.at, At::Register(_)))
}

/// Whether the device's build step gives the row a setting: only the
/// ratchet torque asks.
pub(super) fn builds(ch: &mut dyn Channel, row: &Row) -> Result<bool, Error> {
    if row.quirk != Quirk::Torque {
        return Ok(true);
    }
    // Can the device tune its torque?
    let reply = ch.feature(SMART_SHIFT_ENHANCED, 0, &[])?;
    Ok(reply.first().is_some_and(|b| b & 0x01 != 0))
}

/// A row's setting, as built for a device.
pub(super) struct State {
    pub row: &'static Row,
    /// The current host, once asked (`Quirk::CurrentHost`).
    host: Option<u8>,
    /// The ratchet setting the device has (`Quirk::Torque`).
    pub ratchet: Option<&'static Row>,
}

impl State {
    pub fn new(row: &'static Row) -> Self {
        Self {
            row,
            host: None,
            ratchet: None,
        }
    }

    pub fn readable(&self) -> bool {
        !matches!(self.row.at, At::Feature { read: None, .. })
    }

    pub fn read(&mut self, ch: &mut dyn Channel) -> Result<Value, Error> {
        if !self.readable() {
            return Err(Error::Invalid(format!("{} can't be read", self.row.name)));
        }
        let raw = self.read_raw(ch)?;
        self.row.codec.decode(self.row.name, &raw)
    }

    /// As `Setting.write`: a read first if the value needs it, and nothing
    /// sent when the device already holds the value.
    pub fn write(&mut self, ch: &mut dyn Channel, value: &Value) -> Result<(), Error> {
        let current = if self.row.codec.needs_current() {
            Some(self.read_raw(ch)?)
        } else {
            None
        };
        if let Some(data) = self
            .row
            .codec
            .encode(self.row.name, value, current.as_deref())?
        {
            self.write_raw(ch, data)?;
        }
        Ok(())
    }

    fn read_raw(&mut self, ch: &mut dyn Channel) -> Result<Vec<u8>, Error> {
        match self.row.at {
            At::Register(register) => ch.register(0x81, register, &[]),
            At::Feature { read: None, .. } => Ok(vec![0x00]),
            At::Feature {
                id,
                read: Some(function),
                ..
            } => {
                let params = self.prefix(ch)?;
                let raw = ch.feature(id, function, &params)?;
                Ok(match self.row.quirk {
                    Quirk::SmartShift => smart_shift_read(&raw),
                    _ => raw,
                })
            }
        }
    }

    fn write_raw(&mut self, ch: &mut dyn Channel, mut data: Vec<u8>) -> Result<(), Error> {
        match self.row.at {
            At::Register(register) => {
                ch.register(0x80, register, &data)?;
            }
            At::Feature { id, write, .. } => {
                match self.row.quirk {
                    Quirk::SmartShift => data = smart_shift_write(&data),
                    Quirk::Torque => {
                        // The ratchet's mode goes with it, or the torque
                        // doesn't take (the MX Master 4).
                        if let Some(ratchet) = self.ratchet {
                            let mode = State::new(ratchet).read(ch)?;
                            data[0] = mode.as_u64().unwrap_or(0) as u8;
                        }
                    }
                    Quirk::None | Quirk::CurrentHost | Quirk::Suffix(_) => {}
                }
                let mut params = self.prefix(ch)?;
                params.extend_from_slice(&data);
                if let Quirk::Suffix(suffix) = self.row.quirk {
                    params.extend_from_slice(suffix);
                }
                ch.feature(id, write, &params)?;
            }
        }
        Ok(())
    }

    /// What every request starts with: the current host, for the K375s.
    fn prefix(&mut self, ch: &mut dyn Channel) -> Result<Vec<u8>, Error> {
        if self.row.quirk != Quirk::CurrentHost {
            return Ok(Vec::new());
        }
        let host = match self.host {
            Some(host) => host,
            None => {
                // Without hosts info, Solaar names host 0xFF.
                let host = if ch.table().has(HOSTS_INFO) {
                    let reply = ch.feature(HOSTS_INFO, 0, &[])?;
                    reply.get(3).copied().unwrap_or(0)
                } else {
                    0xFF
                };
                self.host = Some(host);
                host
            }
        };
        Ok(vec![host])
    }
}

/// SmartShift's read: 1 when freespinning, else the speed, at most 50.
fn smart_shift_read(raw: &[u8]) -> Vec<u8> {
    let (mode, speed) = (at(raw, 0), at(raw, 1));
    if mode == 1 {
        vec![1]
    } else {
        vec![speed.min(50)]
    }
}

/// SmartShift's write: mode 0, then the speed; 50 or more is always
/// ratcheted, which the device takes as 255.
fn smart_shift_write(data: &[u8]) -> Vec<u8> {
    let speed = at(data, 0);
    vec![0x00, if speed >= 50 { 0xFF } else { speed }]
}

/// Big-endian bytes as a number, as `common.bytes2int`; missing bytes are 0.
fn number(data: &[u8], start: usize, count: usize) -> i64 {
    (start..start + count).fold(0, |n, i| (n << 8) | i64::from(at(data, i)))
}

/// A number as `count` big-endian bytes, as `common.int2bytes`.
fn bytes(n: i64, count: usize) -> Vec<u8> {
    n.to_be_bytes()[8 - count..].to_vec()
}

impl Codec {
    /// Whether Solaar reads the device before writing.
    fn needs_current(&self) -> bool {
        match self {
            Codec::Toggle { mask, .. } => mask.iter().any(|m| *m != 0xFF),
            Codec::Choice { .. } => false,
            Codec::Range { .. } => true,
        }
    }

    fn decode(&self, name: &str, raw: &[u8]) -> Result<Value, Error> {
        match *self {
            Codec::Toggle {
                on,
                off: _,
                mask,
                skip,
                ..
            } => {
                let n = mask.len();
                let value = number(raw, skip, n) & number(mask, 0, n);
                // Anything but on reads as off, as in Solaar.
                Ok(Value::Bool(value == number(on, 0, n)))
            }
            Codec::Choice { choices, bytes } => {
                let value = number(raw, 0, bytes);
                if choices.iter().any(|(v, _)| *v == value) {
                    Ok(value.into())
                } else {
                    Err(Error::Invalid(format!(
                        "the device holds {value} for {name}, which isn't one of its choices"
                    )))
                }
            }
            Codec::Range {
                min,
                max,
                bytes,
                skip,
                ..
            } => {
                let value = number(raw, skip, bytes);
                if (min..=max).contains(&value) {
                    Ok(value.into())
                } else {
                    Err(Error::Invalid(format!(
                        "the device holds {value} for {name}, outside {min} to {max}"
                    )))
                }
            }
        }
    }

    /// What to send for `value`, or nothing if `current`, the device's,
    /// holds it already.
    fn encode(
        &self,
        name: &str,
        value: &Value,
        current: Option<&[u8]>,
    ) -> Result<Option<Vec<u8>>, Error> {
        let invalid = || Error::Invalid(format!("{value} isn't a value of {name}"));
        match *self {
            Codec::Toggle {
                on,
                off,
                mask,
                prefix,
                ..
            } => {
                let mut out = if value.as_bool().ok_or_else(invalid)? {
                    on.to_vec()
                } else {
                    off.to_vec()
                };
                if let Some(current) = current {
                    // The bits outside the mask stay as they are.
                    for (i, byte) in out.iter_mut().enumerate() {
                        *byte |= at(current, i) & !mask[i];
                    }
                    if current.get(..out.len()) == Some(out.as_slice()) {
                        return Ok(None);
                    }
                }
                Ok(Some([prefix, &out].concat()))
            }
            Codec::Choice { choices, bytes: n } => {
                let value = value.as_i64().ok_or_else(invalid)?;
                if !choices.iter().any(|(v, _)| *v == value) {
                    return Err(invalid());
                }
                Ok(Some(bytes(value, n)))
            }
            Codec::Range {
                min,
                max,
                bytes: n,
                prefix,
                ..
            } => {
                let value = value
                    .as_i64()
                    .filter(|v| (min..=max).contains(v))
                    .ok_or_else(invalid)?;
                if let Some(current) = current
                    && self.decode(name, current)? == value
                {
                    return Ok(None);
                }
                Ok(Some([prefix, &bytes(value, n)].concat()))
            }
        }
    }
}
