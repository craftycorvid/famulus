// SPDX-License-Identifier: GPL-3.0-or-later
//! famulus-budget: starts the famulusd it is given on a private endpoint,
//! subscribes like a UI would, lets it settle, and measures it while idle.
//! Optionally does the same for the `famulus` UI with each renderer.
//!
//! Prints a Markdown table (also appended to `$GITHUB_STEP_SUMMARY`) and exits
//! 1 if the daemon is over its budget in `budgets.toml`. It builds nothing.

mod measure;
mod report;

use famulus_ipc::{Client, Endpoint};
use report::{Budgets, Limits, Row, breaches, markdown, parse_budgets};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

const USAGE: &str = "usage: famulus-budget <famulusd> [--no-tray] [--demo] [--label <text>] \
                     [--ui <famulus>] [--budgets <file>] [--settle <seconds>] [--window <seconds>]";

struct Options {
    daemon: PathBuf,
    no_tray: bool,
    /// `famulusd --demo`, whose idle workers may not wake at all.
    demo: bool,
    label: String,
    ui: Option<PathBuf>,
    budgets: PathBuf,
    /// Time to settle after subscribing (or after the UI starts) before the first sample.
    settle: Duration,
    /// Time between the two samples.
    window: Duration,
}

fn parse(args: Vec<String>) -> Option<Options> {
    let mut args = args.into_iter();
    let daemon = args.next().filter(|a| !a.starts_with('-'))?;
    let mut options = Options {
        daemon: daemon.into(),
        no_tray: false,
        demo: false,
        label: "famulusd".into(),
        ui: None,
        budgets: concat!(env!("CARGO_MANIFEST_DIR"), "/budgets.toml").into(),
        settle: Duration::from_secs(15),
        window: Duration::from_secs(10),
    };
    let seconds = |value: Option<String>| value?.parse().ok().map(Duration::from_secs);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--no-tray" => options.no_tray = true,
            "--demo" => options.demo = true,
            "--label" => options.label = args.next()?,
            "--ui" => options.ui = Some(args.next()?.into()),
            "--budgets" => options.budgets = args.next()?.into(),
            "--settle" => options.settle = seconds(args.next())?,
            "--window" => options.window = seconds(args.next())?,
            _ => return None,
        }
    }
    Some(options)
}

fn main() -> ExitCode {
    let args: Option<Vec<String>> = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string().ok())
        .collect();
    let Some(options) = args.and_then(parse) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(&options) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("famulus-budget: {e}");
            ExitCode::FAILURE
        }
    }
}

/// A child process that is killed when this goes out of scope.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Measures everything; returns whether the daemon stayed within budget.
fn run(options: &Options) -> Result<bool, String> {
    let budgets = std::fs::read_to_string(&options.budgets)
        .map_err(|e| format!("can't read {}: {e}", options.budgets.display()))
        .and_then(|text| {
            parse_budgets(&text).map_err(|e| format!("{}: {e}", options.budgets.display()))
        })?;
    let os = std::env::consts::OS;
    let limits = limits(&budgets, os, options.demo).ok_or_else(|| format!("no budget for {os}"))?;

    let endpoint = private_endpoint();
    let mut daemon = daemon_command(options, &endpoint);
    let mut daemon = Running(
        daemon
            .spawn()
            .map_err(|e| format!("can't start {}: {e}", options.daemon.display()))?,
    );

    // Subscribed, as the UI would be, for the whole measurement.
    let mut client = connect(&endpoint, &mut daemon.0)?;
    client.subscribe().map_err(|e| format!("subscribe: {e}"))?;

    let mut rows = vec![measure(&options.label, &mut daemon.0, options)?];
    if let Some(ui) = &options.ui {
        for renderer in ["femtovg", "software"] {
            let child = Command::new(ui)
                .env(Endpoint::ENV, endpoint.path())
                .env("SLINT_BACKEND", format!("winit-{renderer}"))
                .stdin(Stdio::null())
                .spawn()
                .map_err(|e| format!("can't start {}: {e}", ui.display()))?;
            let mut child = Running(child);
            rows.push(measure(
                &format!("famulus ({renderer})"),
                &mut child.0,
                options,
            )?);
        }
    }
    drop(client);
    drop(daemon);
    if cfg!(unix) {
        // The daemon was killed, so it couldn't remove its socket itself.
        let _ = std::fs::remove_file(endpoint.path());
    }

    let table = markdown(&title(os, options.settle, options.window), &rows);
    print!("{table}");
    if let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut file| file.write_all(table.as_bytes()))
            .map_err(|e| format!("can't write the step summary: {e}"))?;
    }
    let problems = breaches(&rows[0], &limits);
    for problem in &problems {
        eprintln!("famulus-budget: {}: {problem}", rows[0].label);
    }
    Ok(problems.is_empty())
}

/// The limits for `os`. The demo's are the same, except that it may make no
/// wake-ups where they're counted: its workers sit idle.
fn limits(budgets: &Budgets, os: &str, demo: bool) -> Option<Limits> {
    let mut limits = budgets.for_os(os)?.clone();
    if demo {
        limits.idle_wakeups = limits.idle_wakeups.map(|_| 0);
    }
    Some(limits)
}

/// famulusd as the options say, on `endpoint`.
fn daemon_command(options: &Options, endpoint: &Endpoint) -> Command {
    let mut daemon = Command::new(&options.daemon);
    daemon
        .env(Endpoint::ENV, endpoint.path())
        .stdin(Stdio::null());
    if options.no_tray {
        daemon.arg("--no-tray");
    }
    if options.demo {
        daemon.arg("--demo");
    }
    daemon
}

fn title(os: &str, settle: Duration, window: Duration) -> String {
    format!(
        "Idle on {os}: {} s to settle, then a {} s window",
        settle.as_secs(),
        window.as_secs()
    )
}

fn private_endpoint() -> Endpoint {
    let tag = format!("famulus-budget-{}", std::process::id());
    if cfg!(windows) {
        Endpoint::new(format!(r"\\.\pipe\{tag}"))
    } else {
        Endpoint::new(std::env::temp_dir().join(format!("{tag}.sock")))
    }
}

/// Waits up to 10 s for the daemon to answer `hello`.
fn connect(endpoint: &Endpoint, daemon: &mut Child) -> Result<Client, String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match Client::connect(endpoint, "famulus-budget") {
            Ok((client, _)) => return Ok(client),
            Err(e) => {
                if let Ok(Some(status)) = daemon.try_wait() {
                    return Err(format!("famulusd exited ({status}) before answering"));
                }
                if Instant::now() > deadline {
                    return Err(format!("famulusd didn't answer at {endpoint}: {e}"));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn measure(label: &str, child: &mut Child, options: &Options) -> Result<Row, String> {
    let pid = child.id();
    let sample = |child: &mut Child| {
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("{label} exited ({status}) during the measurement"));
        }
        measure::sample(pid).map_err(|e| format!("can't measure {label}: {e}"))
    };
    std::thread::sleep(options.settle);
    let first = sample(child)?;
    std::thread::sleep(options.window);
    let second = sample(child)?;
    Ok(Row::between(label, &first, &second))
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
