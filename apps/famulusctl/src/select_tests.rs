// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use famulus_model::{DeviceInfo, DeviceKind, SupportLevel};

fn device(id: &str, name: &str) -> DeviceStatus {
    DeviceStatus {
        info: DeviceInfo {
            id: id.into(),
            name: name.into(),
            kind: DeviceKind::Mouse,
            driver: "demo".into(),
            support: SupportLevel::Verified,
            via: None,
        },
        online: true,
        battery: None,
    }
}

fn devices() -> Vec<DeviceStatus> {
    vec![
        device("demo:headset", "Arctis Nova 7 (demo)"),
        device("demo:mouse", "PRO X SUPERLIGHT (demo)"),
        device("demo:mouse#2", "PRO X SUPERLIGHT (demo)"),
        device("demo:rival", "Rival 3 Wireless (demo)"),
    ]
}

fn id(devices: &[DeviceStatus], query: &str) -> String {
    select(devices, query)
        .unwrap_or_else(|e| panic!("{query}: {e:?}"))
        .info
        .id
        .clone()
}

fn ambiguous(devices: &[DeviceStatus], query: &str) -> Vec<String> {
    match select(devices, query) {
        Err(Miss::Ambiguous(candidates)) => candidates.iter().map(|d| d.info.id.clone()).collect(),
        other => panic!("{query}: expected candidates, got {other:?}"),
    }
}

#[test]
fn an_exact_id_wins_even_when_it_prefixes_another() {
    assert_eq!(id(&devices(), "demo:mouse"), "demo:mouse");
    assert_eq!(id(&devices(), "demo:mouse#2"), "demo:mouse#2");
}

#[test]
fn a_unique_id_prefix_picks_its_device() {
    assert_eq!(id(&devices(), "demo:r"), "demo:rival");
    assert_eq!(id(&devices(), "demo:h"), "demo:headset");
}

#[test]
fn a_name_fragment_in_any_case_picks_its_device() {
    assert_eq!(id(&devices(), "arctis"), "demo:headset");
    assert_eq!(id(&devices(), "RIVAL 3"), "demo:rival");
}

#[test]
fn more_than_one_match_lists_the_candidates() {
    assert_eq!(
        ambiguous(&devices(), "demo:m"),
        ["demo:mouse", "demo:mouse#2"]
    );
    assert_eq!(
        ambiguous(&devices(), "superlight"),
        ["demo:mouse", "demo:mouse#2"]
    );
    assert_eq!(ambiguous(&devices(), "demo").len(), 4);
}

#[test]
fn no_match_is_nothing() {
    assert_eq!(select(&devices(), "keyboard"), Err(Miss::Nothing));
    assert_eq!(select(&[], "demo"), Err(Miss::Nothing));
}
