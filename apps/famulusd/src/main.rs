// SPDX-License-Identifier: GPL-3.0-or-later
//! famulusd, the Famulus background daemon.
//!
//! Threads: the core (owns all state), the IPC accept thread plus two per
//! client, the hotplug watcher, and the main thread running the tray. See
//! docs/specs/2026-12-05-m0-runtime-spike.md.

mod backend;
mod core;
mod priority;
mod runtime;
mod server;
mod store;
mod tray;
mod worker;

use crate::backend::HidBackend;
use crate::core::{Core, CoreEvent};
use crate::store::Store;
use famulus_ipc::Endpoint;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::OnceLock;
use std::sync::mpsc;

const USAGE: &str = "usage: famulusd [--no-tray] | --version | --help";

#[derive(Debug, PartialEq)]
enum Args {
    Run {
        tray: bool,
        /// `--demo`: the demo driver's devices instead of HID.
        demo: bool,
        /// `--record <dir>`: record each claimed interface's traffic there.
        record: Option<PathBuf>,
    },
    Version,
    Help,
}

fn parse(args: &[OsString]) -> Option<Args> {
    let args: Vec<&str> = args.iter().map(|a| a.to_str()).collect::<Option<_>>()?;
    match args.as_slice() {
        [] => Some(Args::Run {
            tray: true,
            demo: false,
            record: None,
        }),
        ["--no-tray"] => Some(Args::Run {
            tray: false,
            demo: false,
            record: None,
        }),
        ["--version" | "-V"] => Some(Args::Version),
        ["--help" | "-h"] => Some(Args::Help),
        _ => None,
    }
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match parse(&args) {
        Some(Args::Version) => {
            println!("famulusd {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(Args::Help) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some(Args::Run { tray, .. }) => run(tray),
        None => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// The socket file to remove when we exit (Unix only; named pipes vanish by themselves).
static SOCKET_FILE: OnceLock<PathBuf> = OnceLock::new();

fn run(with_tray: bool) -> ExitCode {
    // First, so every thread started below inherits it.
    if let Err(e) = priority::lower() {
        eprintln!("famulusd: can't lower priority: {e}");
    }
    let endpoint = match Endpoint::from_env() {
        Ok(endpoint) => endpoint,
        Err(e) => {
            eprintln!("famulusd: no endpoint: {e}");
            return ExitCode::FAILURE;
        }
    };
    let listener = match famulus_ipc::listen(&endpoint) {
        Ok(listener) => listener,
        // Includes "famulusd is already running at …".
        Err(e) => {
            eprintln!("famulusd: {e}");
            return ExitCode::FAILURE;
        }
    };
    if cfg!(unix) {
        let _ = SOCKET_FILE.set(endpoint.path().to_owned());
    }

    let (core_tx, core_rx) = mpsc::channel();
    let hotplug = core_tx.clone();
    if let Err(e) = famulus_hid::watch_hotplug(Box::new(move || {
        let _ = hotplug.send(CoreEvent::Hotplug);
    })) {
        eprintln!("famulusd: no hotplug events ({e}); devices are only scanned at start-up");
    }
    if let Err(e) = server::spawn(listener, core_tx.clone()) {
        eprintln!("famulusd: can't serve {endpoint}: {e}");
        return ExitCode::FAILURE;
    }

    let (mailbox, inbox) = tray::mailbox();
    let to_tray = mailbox.clone();
    let me = core_tx.clone();
    let started = std::thread::Builder::new()
        .name("core".into())
        .spawn(move || {
            priority::for_this_thread();
            let core = Core::new(
                HidBackend::default(),
                famulus_drivers::all(),
                Store::memory(),
                me,
                Box::new(move |n| to_tray.post(tray::ToUi::Count(n))),
            );
            crate::core::run(core, core_rx);
            // The core has dropped every device handle; nothing else needs closing.
            exit();
        });
    if let Err(e) = started {
        eprintln!("famulusd: can't start the core: {e}");
        return ExitCode::FAILURE;
    }
    tray::run(mailbox, inbox, with_tray, core_tx)
}

fn exit() -> ! {
    if let Some(path) = SOCKET_FILE.get() {
        let _ = std::fs::remove_file(path);
    }
    std::process::exit(0)
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
