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

use crate::backend::{DemoBackend, HidBackend};
use crate::core::{Backend, Core, CoreEvent, Importer};
use crate::store::{Os, Store};
use famulus_drivers::Driver;
use famulus_drivers::steelseries::{STEELSERIES, import};
use famulus_hid::RECORDING_WARNING;
use famulus_ipc::Endpoint;
use serde_json::Map;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::OnceLock;
use std::sync::mpsc;

const USAGE: &str = "usage: famulusd [--no-tray] [--demo | --record <dir>]
       famulusd --version | --help";

const OPTIONS: &str = "  --no-tray       run without a tray icon
  --demo          serve three demo devices instead of HID devices
  --record <dir>  record each claimed interface's HID traffic in <dir>";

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
        ["--version" | "-V"] => return Some(Args::Version),
        ["--help" | "-h"] => return Some(Args::Help),
        _ => {}
    }
    let (mut no_tray, mut demo, mut record) = (None, None, None);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let repeated = match arg {
            "--no-tray" => no_tray.replace(()).is_some(),
            "--demo" => demo.replace(()).is_some(),
            "--record" => {
                let dir = args.next().filter(|dir| !dir.starts_with("--"))?;
                record.replace(PathBuf::from(dir)).is_some()
            }
            _ => return None,
        };
        if repeated {
            return None;
        }
    }
    // The demo has no HID traffic to record.
    if demo.is_some() && record.is_some() {
        return None;
    }
    Some(Args::Run {
        tray: no_tray.is_none(),
        demo: demo.is_some(),
        record,
    })
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match parse(&args) {
        Some(Args::Version) => {
            println!("famulusd {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(Args::Help) => {
            println!("{USAGE}\n\n{OPTIONS}\n\n{RECORDING_WARNING}");
            ExitCode::SUCCESS
        }
        Some(Args::Run { tray, demo, record }) => run(tray, demo, record),
        None => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// The socket file to remove when we exit (Unix only; named pipes vanish by themselves).
static SOCKET_FILE: OnceLock<PathBuf> = OnceLock::new();

fn run(with_tray: bool, demo: bool, record: Option<PathBuf>) -> ExitCode {
    // First, so every thread started below inherits it.
    if let Err(e) = priority::lower() {
        eprintln!("famulusd: can't lower priority: {e}");
    }
    if let Some(dir) = &record
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        eprintln!("famulusd: can't record to {}: {e}", dir.display());
        return ExitCode::FAILURE;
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
    if !demo {
        let hotplug = core_tx.clone();
        if let Err(e) = famulus_hid::watch_hotplug(Box::new(move || {
            let _ = hotplug.send(CoreEvent::Hotplug);
        })) {
            eprintln!("famulusd: no hotplug events ({e}); devices are only scanned at start-up");
        }
    }
    if let Err(e) = server::spawn(listener, core_tx.clone()) {
        eprintln!("famulusd: can't serve {endpoint}: {e}");
        return ExitCode::FAILURE;
    }

    let (mailbox, inbox) = tray::mailbox();
    let to_tray = mailbox.clone();
    let on_count = Box::new(move |n| to_tray.post(tray::ToUi::Count(n)));
    let store = open_store(demo);
    let started = if demo {
        let drivers: Vec<&'static dyn Driver> = vec![&famulus_drivers::demo::DEMO];
        let core = Core::new(
            DemoBackend,
            drivers,
            store,
            core_tx.clone(),
            on_count,
            importer(true, None),
        );
        spawn_core(core, core_rx)
    } else {
        let backend = HidBackend::new(record);
        let rivalcfg = import::rivalcfg_dir(&|name| std::env::var_os(name));
        let core = Core::new(
            backend,
            famulus_drivers::all(),
            store,
            core_tx.clone(),
            on_count,
            importer(false, rivalcfg),
        );
        spawn_core(core, core_rx)
    };
    if let Err(e) = started {
        eprintln!("famulusd: can't start the core: {e}");
        return ExitCode::FAILURE;
    }
    tray::run(mailbox, inbox, with_tray, core_tx)
}

/// What the core imports for a device it sees for the first time: rivalcfg's
/// last-written values for a SteelSeries mouse, from `rivalcfg` (its settings
/// directory), with a log line for each value dropped. Nothing in the demo.
fn importer(demo: bool, rivalcfg: Option<PathBuf>) -> Importer {
    let Some(dir) = rivalcfg.filter(|_| !demo) else {
        return Box::new(|_, _| Map::new());
    };
    Box::new(move |driver, desc| {
        if driver != STEELSERIES.name() {
            return Map::new();
        }
        let imported = import::import(&dir, &desc.key);
        for warning in imported.warnings {
            eprintln!("famulusd: {warning}");
        }
        imported.values
    })
}

/// The device state file's store. The demo keeps its state in memory unless
/// `FAMULUS_CONFIG_DIR` says where to put it, so trying it leaves nothing behind.
fn open_store(demo: bool) -> Store {
    let var = |name: &str| std::env::var_os(name);
    let chosen = var("FAMULUS_CONFIG_DIR").is_some_and(|dir| !dir.is_empty());
    if demo && !chosen {
        return Store::memory();
    }
    match store::config_dir(Os::CURRENT, &var) {
        Some(dir) => Store::open(&dir),
        None => {
            eprintln!("famulusd: no config directory; device state is kept in memory only");
            Store::memory()
        }
    }
}

fn spawn_core<B: Backend + Send + 'static>(
    core: Core<B>,
    events: mpsc::Receiver<CoreEvent>,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("core".into())
        .spawn(move || {
            priority::for_this_thread();
            crate::core::run(core, events);
            // Workers hold their own device handles; exiting closes them.
            exit();
        })
        .map(drop)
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
