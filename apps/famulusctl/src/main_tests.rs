// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn args(list: &[&str]) -> Option<Command> {
    parse(&list.iter().map(|a| a.to_string()).collect::<Vec<_>>())
}

fn set(device: &str, setting: &str, value: Input) -> Option<Command> {
    Some(Command::Set {
        device: device.into(),
        setting: setting.into(),
        value,
    })
}

#[test]
fn commands_and_their_arguments() {
    assert_eq!(args(&["status"]), Some(Command::Status));
    assert_eq!(args(&["list"]), Some(Command::List));
    assert_eq!(args(&["watch"]), Some(Command::Watch));
    assert_eq!(
        args(&["show", "rival"]),
        Some(Command::Show {
            device: "rival".into()
        })
    );
    assert_eq!(
        args(&["get", "rival", "color"]),
        Some(Command::Get {
            device: "rival".into(),
            setting: "color".into()
        })
    );
    assert_eq!(args(&["probe"]), Some(Command::Probe { device: None }));
    assert_eq!(
        args(&["probe", "rival"]),
        Some(Command::Probe {
            device: Some("rival".into())
        })
    );
    assert_eq!(args(&["--version"]), Some(Command::Version));
    assert_eq!(args(&["-h"]), Some(Command::Help));
}

#[test]
fn set_takes_a_value_json_or_nothing() {
    assert_eq!(
        args(&["set", "rival", "color", "#ff0000"]),
        set("rival", "color", Input::Text("#ff0000".into()))
    );
    assert_eq!(
        args(&["set", "arctis", "equalizer", "0=-3"]),
        set("arctis", "equalizer", Input::Text("0=-3".into())),
        "a value may start with anything but --json"
    );
    assert_eq!(
        args(&["set", "arctis", "sidetone", "-5"]),
        set("arctis", "sidetone", Input::Text("-5".into()))
    );
    assert_eq!(
        args(&["set", "rival", "color", "--json", "\"#ff0000\""]),
        set("rival", "color", Input::Json("\"#ff0000\"".into()))
    );
    assert_eq!(
        args(&["set", "rival", "rainbow"]),
        set("rival", "rainbow", Input::Nothing)
    );
}

#[test]
fn anything_else_is_a_usage_error() {
    for bad in [
        &[][..],
        &["show"],
        &["show", "a", "b"],
        &["get", "a"],
        &["set", "a"],
        &["set", "a", "b", "c", "d"],
        &["set", "a", "b", "--json"],
        &["set", "a", "b", "--json", "1", "2"],
        &["probe", "a", "b"],
        &["list", "extra"],
        &["frobnicate"],
    ] {
        assert_eq!(args(bad), None, "{bad:?}");
    }
}
