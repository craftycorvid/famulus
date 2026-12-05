// SPDX-License-Identifier: GPL-3.0-or-later
//! Values to reports, as rivalcfg's handlers make them.

use crate::DriverError;
use famulus_devicedb::{Connection, Request, SettingDef};
use famulus_hid::ReportType;
use serde_json::Value;

/// The report for `value`, which the device core has already checked
/// against the setting's spec: report id 0, the command over `connection`,
/// the value's bytes and the suffix, padded to the packet length. A value
/// rivalcfg would refuse is refused here, with nothing sent.
pub fn encode(
    def: &SettingDef,
    connection: Connection,
    value: &Value,
) -> Result<(ReportType, Vec<u8>), DriverError> {
    let _ = (def, connection, value);
    todo!("encoding a value")
}

/// The report for a save, battery or firmware request.
pub fn request(request: &Request) -> (ReportType, Vec<u8>) {
    let _ = request;
    todo!("a request's report")
}
