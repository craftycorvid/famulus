// SPDX-License-Identifier: GPL-3.0-or-later
//! Compiles the window's Slint markup (`ui/`) into Rust.

fn main() {
    slint_build::compile("ui/main-window.slint").expect("the window's Slint markup compiles");
}
