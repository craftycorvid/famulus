// SPDX-License-Identifier: GPL-3.0-or-later
//! dist/linux/70-famulus.rules: generated from the tables, and kept in step
//! with them (m1-steelseries criterion 10, m1-logitech criterion 4).

use famulus_devicedb::{families, logitech, udev_rules};
use std::collections::BTreeSet;

const RULES: &str = include_str!("../../../dist/linux/70-famulus.rules");
const REGENERATE: &str =
    "cargo run -q -p famulus-devicedb --example udev-rules > dist/linux/70-famulus.rules";

#[test]
fn the_rules_file_is_what_the_tables_generate() {
    assert!(
        udev_rules() == RULES,
        "dist/linux/70-famulus.rules is out of date: regenerate it with\n  {REGENERATE}"
    );
}

#[test]
fn there_is_one_rule_per_usb_id_and_nothing_else() {
    let text = udev_rules();
    let rules: Vec<&str> = text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let mut found = BTreeSet::new();
    for rule in &rules {
        assert!(rule.starts_with(r#"SUBSYSTEM=="hidraw", "#), "{rule}");
        assert!(rule.ends_with(r#", TAG+="uaccess""#), "{rule}");
        let field = |name: &str| {
            let start = rule.find(&format!("ATTRS{{{name}}}==\"")).expect(name) + name.len() + 10;
            rule[start..start + 4].to_string()
        };
        assert!(
            found.insert(format!("{}:{}", field("idVendor"), field("idProduct"))),
            "a second rule for {rule}"
        );
    }
    let steelseries = families()
        .iter()
        .flat_map(|f| f.models)
        .flat_map(|m| m.usb)
        .map(|(_, usb)| *usb);
    let t = logitech::tables();
    let logitech = t
        .receivers
        .iter()
        .map(|r| r.usb)
        .chain(t.devices.iter().filter_map(|d| Some(d.usb?.0)))
        .chain(t.wired.iter().copied());
    let defined: BTreeSet<String> = steelseries
        .chain(logitech)
        .map(|usb| usb.to_string())
        .collect();
    assert_eq!(found, defined);
    // Logitech devices with a USB ID: 35 descriptors and the DEX over its cable.
    assert_eq!(rules.len(), 76 + 25 + 36 + 28);
}

#[test]
fn the_rules_say_where_they_come_from_and_how_to_install_them() {
    let rules = udev_rules();
    assert!(rules.contains(REGENERATE), "{rules}");
    assert!(rules.contains("udevadm"), "{rules}");
    for name in [
        "# SteelSeries Aerox 9 Wireless, 2.4 GHz\n",
        "# Logitech Lightspeed Receiver\n",
        "# Logitech PRO X Wireless Gaming Headset\n",
        "# Logitech PRO Gaming Keyboard\n",
        "# Logitech wired device, from Solaar's range\n",
    ] {
        assert!(
            rules.contains(name),
            "each rule is named: {name:?} in {rules}"
        );
    }
    assert!(
        !rules.contains("Logitech Logitech"),
        "a name that has the brand doesn't get it twice"
    );
}
