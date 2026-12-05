// SPDX-License-Identifier: GPL-3.0-or-later
//! `famulusd --demo`: three made-up devices, so everything can be tried
//! without hardware. Ported from the prototype's
//! `prototype/famulus/backends/demo.py`, with M1's locks and persistence.
//!
//! Each device is a pseudo-interface (vendor 0) that [`DemoDriver`] claims, so
//! it goes the same way as a real interface: claimed, given a worker, started.

use crate::{Cx, DeviceDesc, Driver, DriverError, Session};
use famulus_model::HidInterface;
use serde_json::Value;

/// The vendor id of the pseudo-interfaces; no real USB vendor has it.
pub const VENDOR: u16 = 0;

/// The pseudo-interfaces `--demo` scans instead of HID.
pub fn interfaces() -> Vec<HidInterface> {
    todo!("demo::interfaces")
}

pub struct DemoDriver;

pub static DEMO: DemoDriver = DemoDriver;

impl Driver for DemoDriver {
    fn name(&self) -> &'static str {
        "demo"
    }

    fn claims(&self, interface: &HidInterface) -> bool {
        let _ = interface;
        todo!("DemoDriver::claims")
    }

    fn start(&self, interface: &HidInterface) -> Box<dyn Session> {
        let _ = interface;
        todo!("DemoDriver::start")
    }
}

struct DemoSession {
    desc: DeviceDesc,
}

impl Session for DemoSession {
    fn start(&mut self, cx: &mut Cx) {
        let _ = (cx, &self.desc);
        todo!("DemoSession::start")
    }

    fn read(&mut self, cx: &mut Cx, key: &str, setting: &str) -> Result<Value, DriverError> {
        let _ = (cx, key, setting);
        todo!("DemoSession::read")
    }

    fn write(
        &mut self,
        cx: &mut Cx,
        key: &str,
        setting: &str,
        value: &Value,
    ) -> Result<Value, DriverError> {
        let _ = (cx, key, setting, value);
        todo!("DemoSession::write")
    }

    fn probe(&mut self, cx: &mut Cx, key: &str) -> Value {
        let _ = (cx, key);
        todo!("DemoSession::probe")
    }
}
