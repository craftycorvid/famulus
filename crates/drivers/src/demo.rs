// SPDX-License-Identifier: GPL-3.0-or-later
//! `famulusd --demo`: three made-up devices, so everything can be tried
//! without hardware. Ported from the prototype's
//! `prototype/famulus/backends/demo.py`, with M1's locks and persistence.
//!
//! Each device is a pseudo-interface (vendor 0) that [`DemoDriver`] claims, so
//! it goes the same way as a real interface: claimed, given a worker, started.

use crate::{Cx, DeviceDesc, Driver, DriverError, Session, SessionEvent};
use famulus_model::{
    Battery, BatteryState, Choice, DeviceKind, Group, HidInterface, Kind, Persistence, SettingSpec,
    SupportLevel,
};
use serde_json::{Map, Value, json};

/// The vendor id of the pseudo-interfaces; no real USB vendor has it.
pub const VENDOR: u16 = 0;

const MOUSE: u16 = 1;
const HEADSET: u16 = 2;
const RIVAL: u16 = 3;

/// The pseudo-interfaces `--demo` scans instead of HID.
pub fn interfaces() -> Vec<HidInterface> {
    [
        (MOUSE, "PRO X SUPERLIGHT (demo)"),
        (HEADSET, "Arctis Nova 7 (demo)"),
        (RIVAL, "Rival 3 Wireless (demo)"),
    ]
    .into_iter()
    .map(|(product_id, product)| HidInterface {
        id: format!("{VENDOR:04x}:{product_id:04x}:0"),
        vendor_id: VENDOR,
        product_id,
        interface_number: 0,
        usage_page: 0xff00,
        usage: 1,
        manufacturer: "Famulus demo".into(),
        product: product.into(),
    })
    .collect()
}

pub struct DemoDriver;

pub static DEMO: DemoDriver = DemoDriver;

impl Driver for DemoDriver {
    fn name(&self) -> &'static str {
        "demo"
    }

    fn claims(&self, interface: &HidInterface) -> bool {
        interface.vendor_id == VENDOR && matches!(interface.product_id, MOUSE | HEADSET | RIVAL)
    }

    fn start(&self, interface: &HidInterface) -> Box<dyn Session> {
        Box::new(match interface.product_id {
            MOUSE => mouse(),
            HEADSET => headset(),
            _ => rival(),
        })
    }
}

struct DemoSession {
    desc: DeviceDesc,
    /// Every setting's value, write-only ones included: the device "knows" them.
    values: Map<String, Value>,
    battery: Battery,
}

impl DemoSession {
    fn spec(&self, setting: &str) -> Result<&SettingSpec, DriverError> {
        self.desc
            .settings
            .iter()
            .find(|s| s.id == setting)
            .ok_or_else(|| DriverError::Rejected(format!("no setting {setting:?}")))
    }
}

impl Session for DemoSession {
    fn start(&mut self, cx: &mut Cx) {
        let key = self.desc.key.clone();
        cx.emit(SessionEvent::Appeared(self.desc.clone()));
        let readable = self
            .desc
            .settings
            .iter()
            .filter(|s| s.readable)
            .filter_map(|s| Some((s.id.clone(), self.values.get(&s.id)?.clone())))
            .collect();
        cx.emit(SessionEvent::Online {
            key: key.clone(),
            values: readable,
        });
        cx.emit(SessionEvent::Battery {
            key,
            battery: Some(self.battery.clone()),
        });
    }

    fn read(&mut self, _cx: &mut Cx, _key: &str, setting: &str) -> Result<Value, DriverError> {
        if !self.spec(setting)?.readable {
            return Err(DriverError::Rejected(format!("{setting} can't be read")));
        }
        Ok(self.values.get(setting).cloned().unwrap_or(Value::Null))
    }

    fn write(
        &mut self,
        _cx: &mut Cx,
        _key: &str,
        setting: &str,
        value: &Value,
    ) -> Result<Value, DriverError> {
        if self.spec(setting)?.kind != Kind::Action {
            self.values.insert(setting.into(), value.clone());
        }
        Ok(value.clone())
    }

    fn probe(&mut self, _cx: &mut Cx, key: &str) -> Value {
        json!({
            "driver": "demo",
            "device": key,
            "name": self.desc.name,
            "settings": self.desc.settings,
        })
    }
}

fn desc(key: &str, name: &str, kind: DeviceKind, brand: &str, connection: &str) -> DeviceDesc {
    DeviceDesc {
        key: key.into(),
        name: name.into(),
        kind,
        support: SupportLevel::Verified,
        via: None,
        connection: None,
        details: vec![
            ("Made like".into(), brand.into()),
            ("Connection".into(), connection.into()),
        ],
        settings: Vec::new(),
    }
}

fn choices(values: impl IntoIterator<Item = i64>, unit: &str) -> Vec<Choice> {
    values
        .into_iter()
        .map(|v| Choice(json!(v), format!("{v}{unit}")))
        .collect()
}

fn session(desc: DeviceDesc, values: Value, battery: Battery) -> DemoSession {
    let Value::Object(values) = values else {
        unreachable!("demo values are an object")
    };
    DemoSession {
        desc,
        values,
        battery,
    }
}

/// A Logitech-like mouse: onboard profiles lock the DPI and report rate, and
/// the daemon keeps all three (`host`).
fn mouse() -> DemoSession {
    let dpi = choices((100..=32000).step_by(50), "");
    let host = Persistence::Host;
    let mut desc = desc(
        "mouse",
        "PRO X SUPERLIGHT (demo)",
        DeviceKind::Mouse,
        "Logitech",
        "Lightspeed receiver",
    );
    desc.settings = vec![
        SettingSpec::new(
            "onboard_profiles",
            "Onboard profiles",
            Kind::Choice,
            Group::Performance,
        )
        .description("While a profile is on, the mouse uses the DPI and report rate stored in it.")
        .choices(vec![
            Choice(json!(0), "Disabled".into()),
            Choice(json!(1), "Profile 1".into()),
        ])
        .persistence(host)
        .role("onboard_profiles"),
        SettingSpec::new(
            "dpi_extended",
            "Sensitivity (DPI)",
            Kind::ChoiceMap,
            Group::Performance,
        )
        .keys(vec![(json!("X"), "X".into()), (json!("Y"), "Y".into())])
        .key_choices(vec![(json!("X"), dpi.clone()), (json!("Y"), dpi)])
        .locked_by("onboard_profiles", vec![json!(0)])
        .persistence(host)
        .role("dpi"),
        SettingSpec::new(
            "report_rate",
            "Report rate",
            Kind::Choice,
            Group::Performance,
        )
        .choices(choices([125, 250, 500, 1000, 2000, 4000, 8000], " Hz"))
        .locked_by("onboard_profiles", vec![json!(0)])
        .persistence(host)
        .role("polling_rate"),
        SettingSpec::new(
            "hires",
            "Scroll wheel high resolution",
            Kind::Toggle,
            Group::Input,
        ),
    ];
    session(
        desc,
        json!({
            "onboard_profiles": 0,
            "dpi_extended": [["X", 800], ["Y", 800]],
            "report_rate": 1000,
            "hires": true,
        }),
        Battery {
            level: Some(73),
            state: BatteryState::Discharging,
            voltage_mv: Some(3900),
        },
    )
}

/// A headset that keeps its own settings (`flash`).
fn headset() -> DemoSession {
    let flash = Persistence::Flash;
    let bands = [
        "32", "64", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
    ];
    let mut desc = desc(
        "headset",
        "Arctis Nova 7 (demo)",
        DeviceKind::Headset,
        "SteelSeries",
        "2.4 GHz dongle",
    );
    desc.settings = vec![
        SettingSpec::new("sidetone", "Sidetone", Kind::Range, Group::Audio)
            .range(0, 128, 1)
            .persistence(flash)
            .role("sidetone"),
        SettingSpec::new("equalizer", "Equalizer", Kind::MultiRange, Group::Audio)
            .range(-12, 12, 1)
            .unit(" dB")
            .keys(
                bands
                    .iter()
                    .enumerate()
                    .map(|(i, label)| (json!(i), (*label).into()))
                    .collect(),
            )
            .persistence(flash)
            .role("equalizer"),
        SettingSpec::new("auto_off", "Inactive time", Kind::Range, Group::Power)
            .range(0, 90, 5)
            .unit(" min")
            .persistence(flash)
            .role("sleep_timer"),
    ];
    let flat: Vec<Value> = (0..bands.len()).map(|i| json!([i, 0])).collect();
    session(
        desc,
        json!({"sidetone": 40, "equalizer": flat, "auto_off": 30}),
        Battery {
            level: Some(100),
            state: BatteryState::Charging,
            voltage_mv: None,
        },
    )
}

/// A SteelSeries-like mouse that can't report anything back: every setting is
/// write-only, and the device keeps it (`flash`).
fn rival() -> DemoSession {
    let flash = Persistence::Flash;
    let mut desc = desc(
        "rival",
        "Rival 3 Wireless (demo)",
        DeviceKind::Mouse,
        "SteelSeries",
        "2.4 GHz dongle",
    );
    desc.settings = vec![
        SettingSpec::new(
            "sensitivity",
            "Sensitivity presets",
            Kind::DpiPresets,
            Group::Performance,
        )
        .range(100, 18000, 100)
        .max_items(5)
        .unit(" DPI")
        .write_only()
        .persistence(flash)
        .role("dpi"),
        SettingSpec::new(
            "polling_rate",
            "Polling rate",
            Kind::Choice,
            Group::Performance,
        )
        .choices(choices([125, 250, 500, 1000], " Hz"))
        .write_only()
        .persistence(flash)
        .role("polling_rate"),
        SettingSpec::new("color", "Logo color", Kind::Color, Group::Lighting)
            .write_only()
            .persistence(flash)
            .role("lighting"),
        SettingSpec::new("reactive", "Reactive color", Kind::Color, Group::Lighting)
            .description("Lights up on each click; off for none.")
            .allow_off()
            .write_only()
            .persistence(flash)
            .role("lighting"),
        SettingSpec::new("rainbow", "Rainbow effect", Kind::Action, Group::Lighting)
            .write_only()
            .persistence(flash)
            .role("lighting"),
    ];
    session(
        desc,
        json!({}),
        Battery {
            level: Some(15),
            state: BatteryState::Discharging,
            voltage_mv: None,
        },
    )
}
