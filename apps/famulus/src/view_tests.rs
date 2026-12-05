// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use famulus_model::HidInterface;

fn iface(id: &str, product: &str) -> HidInterface {
    HidInterface {
        id: id.into(),
        vendor_id: 0x046d,
        product_id: 0xc54d,
        interface_number: 2,
        usage_page: 0xff00,
        usage: 1,
        manufacturer: "Logitech".into(),
        product: product.into(),
    }
}

fn ids(view: &View) -> Vec<&str> {
    view.devices.iter().map(|d| d.id.as_str()).collect()
}

#[test]
fn it_starts_out_connecting() {
    let view = View::default();
    assert!(!view.connected);
    assert!(!view.can_retry, "no retry while the first attempt runs");
    assert_eq!(view.status, "Connecting to famulusd…");
}

#[test]
fn connecting_then_listing_fills_the_view() {
    let mut view = View::default();
    view.apply(Update::Connected {
        daemon: "famulusd".into(),
        version: "0.1.0-dev".into(),
    });
    view.apply(Update::Devices(vec![iface("a", "One"), iface("b", "Two")]));
    assert!(view.connected && !view.can_retry);
    assert_eq!(view.status, "Connected to famulusd 0.1.0-dev");
    assert_eq!(ids(&view), ["a", "b"]);
}

#[test]
fn events_add_replace_and_remove_by_id() {
    let mut view = View::default();
    view.apply(Update::Devices(vec![iface("a", "One")]));
    view.apply(Update::Added(iface("b", "Two")));
    // An event for something the list already had (it raced the list) replaces it.
    view.apply(Update::Added(iface("a", "One again")));
    assert_eq!(ids(&view), ["a", "b"]);
    assert_eq!(view.devices[0].product, "One again");
    view.apply(Update::Removed("a".into()));
    view.apply(Update::Removed("never-there".into()));
    assert_eq!(ids(&view), ["b"]);
}

#[test]
fn losing_the_daemon_clears_the_list_and_offers_a_retry() {
    let mut view = View::default();
    view.apply(Update::Devices(vec![iface("a", "One")]));
    view.apply(Update::Disconnected("famulusd isn't running".into()));
    assert!(!view.connected && view.can_retry);
    assert!(view.devices.is_empty());
    assert_eq!(view.status, "famulusd isn't running");
}

#[test]
fn retrying_goes_back_to_connecting() {
    let mut view = View::default();
    view.apply(Update::Disconnected("famulusd isn't running".into()));
    view.retrying();
    assert_eq!(view, View::default());
}

#[test]
fn rows_name_the_device_once_and_give_id_and_usage() {
    let mut d = iface("1038:1858:3", "SteelSeries Aerox 9 Wireless");
    d.manufacturer = "SteelSeries".into();
    assert_eq!(
        row_text(&d),
        (
            "SteelSeries Aerox 9 Wireless".into(),
            "1038:1858:3 · usage ff00:0001".into()
        )
    );
    assert_eq!(
        row_text(&iface("046d:c54d:2", "USB Receiver")).0,
        "Logitech USB Receiver"
    );
    let mut unnamed = iface("x", "");
    unnamed.manufacturer.clear();
    assert_eq!(row_text(&unnamed).0, "(unnamed)");
}
