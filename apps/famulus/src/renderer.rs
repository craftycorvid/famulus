// SPDX-License-Identifier: GPL-3.0-or-later
//! Which Slint backend and renderer to use.
//!
//! Both renderers are built in. The software renderer is the default: idle on
//! Linux it measured 3.3 MiB private / 20 MiB resident against femtovg's
//! 20.6 / 124 MiB (docs/DESIGN.md, P4). `SLINT_BACKEND` still chooses.

use std::ffi::OsStr;

/// The backend to select, or None to let Slint read `SLINT_BACKEND` itself.
pub fn default_backend(slint_backend: Option<&OsStr>) -> Option<&'static str> {
    match slint_backend {
        Some(value) if !value.is_empty() => None,
        _ => Some("winit-software"),
    }
}

#[cfg(test)]
#[path = "renderer_tests.rs"]
mod tests;
