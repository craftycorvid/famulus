// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use famulus_ipc::Event;
use famulus_model::HidInterface;

fn iface(id: &str, page: u16, usage: u16, manufacturer: &str, product: &str) -> HidInterface {
    HidInterface {
        id: id.into(),
        vendor_id: 0x046d,
        product_id: 0x0af7,
        interface_number: 3,
        usage_page: page,
        usage,
        manufacturer: manufacturer.into(),
        product: product.into(),
    }
}

#[test]
fn an_empty_list_says_so() {
    assert_eq!(table(&[]), "No supported devices.\n");
}

#[test]
fn the_table_has_aligned_columns() {
    let devices = [
        iface("046d:0af7:3", 0xff00, 1, "Logitech", "PRO X 2 LIGHTSPEED"),
        iface(
            "1038:1858:3:0a1b2c3d",
            0xffc0,
            1,
            "SteelSeries",
            "Aerox 9 Wireless",
        ),
        iface("046d:0aaa:3", 0xff43, 0x0202, "", ""),
    ];
    assert_eq!(
        table(&devices),
        "\
ID                    USAGE      DEVICE
046d:0af7:3           ff00:0001  Logitech PRO X 2 LIGHTSPEED
1038:1858:3:0a1b2c3d  ffc0:0001  SteelSeries Aerox 9 Wireless
046d:0aaa:3           ff43:0202  (unnamed)
"
    );
}

#[test]
fn events_are_one_line_each() {
    let added = Event::DeviceAdded(iface(
        "046d:0af7:3",
        0xff00,
        1,
        "Logitech",
        "PRO X 2 LIGHTSPEED",
    ));
    assert_eq!(
        event_line(&added),
        "added    046d:0af7:3  ff00:0001  Logitech PRO X 2 LIGHTSPEED"
    );
    let removed = Event::DeviceRemoved {
        id: "046d:0af7:3".into(),
    };
    assert_eq!(event_line(&removed), "removed  046d:0af7:3");
}

#[test]
fn a_product_that_already_names_its_maker_is_not_prefixed_again() {
    let d = iface(
        "1038:1858:3",
        0xffc0,
        1,
        "SteelSeries",
        "SteelSeries Aerox 9 Wireless",
    );
    assert_eq!(
        event_line(&Event::DeviceAdded(d)),
        "added    1038:1858:3  ffc0:0001  SteelSeries Aerox 9 Wireless"
    );
}
