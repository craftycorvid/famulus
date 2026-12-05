// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use std::ffi::OsStr;

#[test]
fn without_slint_backend_the_software_renderer_is_chosen() {
    assert_eq!(default_backend(None), Some("winit-software"));
    assert_eq!(
        default_backend(Some(OsStr::new(""))),
        Some("winit-software")
    );
}

#[test]
fn slint_backend_wins_when_set() {
    assert_eq!(default_backend(Some(OsStr::new("winit-femtovg"))), None);
}
