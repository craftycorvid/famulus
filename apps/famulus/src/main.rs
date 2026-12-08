// SPDX-License-Identifier: GPL-3.0-or-later
//! famulus, the Famulus window. The window itself lives in the library, so its
//! tests can reach it.

fn main() -> Result<(), slint::PlatformError> {
    famulus::run()
}
