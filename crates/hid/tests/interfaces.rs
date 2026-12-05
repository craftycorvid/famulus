// SPDX-License-Identifier: GPL-3.0-or-later
//! Which interfaces we report, what we call them, and what changed.

use famulus_hid::{RawInterface, describe, diff, is_supported};
use famulus_model::HidInterface;

fn raw(vid: u16, pid: u16, iface: i32, page: u16, usage: u16, path: &str) -> RawInterface {
    RawInterface {
        vendor_id: vid,
        product_id: pid,
        interface_number: iface,
        usage_page: page,
        usage,
        manufacturer: Some("Maker".into()),
        product: None,
        path: path.into(),
    }
}

#[test]
fn only_vendor_pages_of_supported_vendors_count() {
    assert!(is_supported(0x046d, 0xff00)); // Logitech HID++
    assert!(is_supported(0x046d, 0xff43)); // Logitech headset vendor page
    assert!(is_supported(0x1038, 0xffc0)); // SteelSeries
    assert!(!is_supported(0x046d, 0x0001)); // Logitech, generic desktop (mouse/keyboard input)
    assert!(!is_supported(0x046d, 0x000c)); // consumer control
    assert!(!is_supported(0x320f, 0xff00)); // unsupported vendor (Glorious)
    assert!(!is_supported(0x1038, 0xfeff));
}

#[test]
fn ids_are_vendor_product_interface_when_unique() {
    let found = describe(vec![
        raw(0x046d, 0xc54d, 2, 0xff00, 1, "/dev/hidraw1"),
        raw(0x1038, 0x1858, 3, 0xffc0, 1, "/dev/hidraw7"),
    ]);
    let ids: Vec<_> = found.iter().map(|f| f.info.id.as_str()).collect();
    assert_eq!(ids, ["046d:c54d:2", "1038:1858:3"]);
    assert_eq!(found[0].path, "/dev/hidraw1");
}

#[test]
fn colliding_ids_get_a_path_hash_and_stay_distinct_and_stable() {
    // macOS and Windows report each top-level collection separately, so one
    // interface can appear more than once; so can two identical devices.
    let input = || {
        vec![
            raw(
                0x046d,
                0xc54d,
                2,
                0xff00,
                1,
                r"\\?\hid#vid_046d&pid_c54d&mi_02&col01#a",
            ),
            raw(
                0x046d,
                0xc54d,
                2,
                0xff00,
                2,
                r"\\?\hid#vid_046d&pid_c54d&mi_02&col02#a",
            ),
            raw(
                0x046d,
                0xc54d,
                1,
                0xff00,
                1,
                r"\\?\hid#vid_046d&pid_c54d&mi_01#a",
            ),
        ]
    };
    let ids: Vec<String> = describe(input()).into_iter().map(|f| f.info.id).collect();
    assert_eq!(ids.len(), 3);
    assert!(
        ids[0].starts_with("046d:c54d:2:") && ids[1].starts_with("046d:c54d:2:"),
        "{ids:?}"
    );
    assert_ne!(ids[0], ids[1]);
    assert_eq!(
        ids[2], "046d:c54d:1",
        "an interface without a twin keeps the short id"
    );
    let again: Vec<String> = describe(input()).into_iter().map(|f| f.info.id).collect();
    assert_eq!(ids, again);
}

#[test]
fn unsupported_interfaces_are_dropped_and_missing_strings_are_empty() {
    let found = describe(vec![
        raw(0x046d, 0xc54d, 0, 0x0001, 2, "/dev/hidraw0"),
        raw(0x046d, 0xc54d, 2, 0xff00, 1, "/dev/hidraw1"),
    ]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].info.manufacturer, "Maker");
    assert_eq!(found[0].info.product, "");
}

fn iface(id: &str) -> HidInterface {
    HidInterface {
        id: id.into(),
        vendor_id: 1,
        product_id: 2,
        interface_number: 0,
        usage_page: 0xff00,
        usage: 1,
        manufacturer: String::new(),
        product: String::new(),
    }
}

#[test]
fn diff_reports_added_and_removed_by_id() {
    let old = [iface("a"), iface("b")];
    let new = [iface("b"), iface("c")];
    let (added, removed) = diff(&old, &new);
    assert_eq!(added, [iface("c")]);
    assert_eq!(removed, ["a".to_string()]);
    let (added, removed) = diff(&new, &new);
    assert!(added.is_empty() && removed.is_empty());
}

#[test]
fn the_hotplug_watcher_starts() {
    famulus_hid::watch_hotplug(Box::new(|| {})).expect("hotplug watcher");
}

#[test]
fn collections_sharing_a_path_are_one_interface() {
    // Linux (hidraw) and macOS list every top-level collection of an
    // interface separately, all with the interface's one path. One path is
    // one thing to open, so it is reported once, as its first vendor collection.
    let found = describe(vec![
        raw(0x046d, 0xc54d, 2, 0x0001, 0x0080, "/dev/hidraw1"),
        raw(0x046d, 0xc54d, 2, 0xff00, 1, "/dev/hidraw1"),
        raw(0x046d, 0xc54d, 2, 0xff00, 2, "/dev/hidraw1"),
        raw(0x046d, 0x0aba, 3, 0xff43, 0x0202, "/dev/hidraw4"),
        raw(0x046d, 0x0aba, 3, 0xff00, 1, "/dev/hidraw4"),
    ]);
    let summary: Vec<(&str, u16, u16)> = found
        .iter()
        .map(|f| (f.info.id.as_str(), f.info.usage_page, f.info.usage))
        .collect();
    assert_eq!(
        summary,
        [("046d:c54d:2", 0xff00, 1), ("046d:0aba:3", 0xff43, 0x0202)]
    );
}
