// SPDX-License-Identifier: GPL-3.0-or-later
//! Compiles the window's Slint markup (`ui/`) into Rust.
//!
//! Debug builds keep the element debug info that Slint's testing backend
//! needs to find elements (tests/components.rs); release builds leave it out.

fn main() {
    let debug = std::env::var("PROFILE").as_deref() == Ok("debug");
    let config = slint_build::CompilerConfiguration::new().with_debug_info(debug);
    slint_build::compile_with_config("ui/main-window.slint", config)
        .expect("the window's Slint markup compiles");
}
