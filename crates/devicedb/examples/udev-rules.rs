// SPDX-License-Identifier: GPL-3.0-or-later
//! Prints the udev rules for dist/linux/70-famulus.rules.

fn main() {
    print!("{}", famulus_devicedb::udev_rules());
}
