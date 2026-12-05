// SPDX-License-Identifier: GPL-3.0-or-later
//! `famulusctl`: the Famulus command-line client. A stub until M0 spec 2 (runtime spike).

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--version" || flag == "-V" => {
            println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: {} --version", env!("CARGO_PKG_NAME"));
            ExitCode::from(2)
        }
    }
}
