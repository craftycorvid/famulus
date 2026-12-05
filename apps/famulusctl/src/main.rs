// SPDX-License-Identifier: GPL-3.0-or-later
//! famulusctl, the Famulus command-line client.
//!
//! Exit codes: 0 on success, 1 when the daemon can't be reached or fails,
//! 2 for usage errors.

mod output;

use famulus_ipc::{Client, ClientError, Endpoint};
use std::io::ErrorKind;
use std::process::ExitCode;

const USAGE: &str = "usage: famulusctl status | list | watch | --version | --help";

enum Command {
    Status,
    List,
    Watch,
    Version,
    Help,
}

fn parse(args: &[String]) -> Option<Command> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    Some(match args.as_slice() {
        ["status"] => Command::Status,
        ["list"] => Command::List,
        ["watch"] => Command::Watch,
        ["--version" | "-V"] => Command::Version,
        ["--help" | "-h"] => Command::Help,
        _ => return None,
    })
}

fn main() -> ExitCode {
    let args: Option<Vec<String>> = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string().ok())
        .collect();
    let Some(command) = args.as_deref().and_then(parse) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match command {
        Command::Version => println!("famulusctl {}", env!("CARGO_PKG_VERSION")),
        Command::Help => println!("{USAGE}"),
        Command::Status | Command::List | Command::Watch => {
            if let Err(message) = talk(command) {
                eprintln!("famulusctl: {message}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

/// Runs a command that needs the daemon. Errors come back as one line.
fn talk(command: Command) -> Result<(), String> {
    let endpoint = Endpoint::from_env().map_err(|e| format!("no endpoint: {e}"))?;
    let (mut client, hello) = Client::connect(&endpoint, "famulusctl").map_err(|e| match e {
        ClientError::Io(e)
            if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) =>
        {
            format!("famulusd isn't running (nothing at {endpoint})")
        }
        e => format!("can't talk to famulusd at {endpoint}: {e}"),
    })?;
    let failed = |e: ClientError| format!("famulusd at {endpoint}: {e}");
    match command {
        Command::Status => println!(
            "{} {} (protocol {}) at {endpoint}",
            hello.daemon, hello.version, hello.protocol
        ),
        Command::List => print!("{}", output::table(&client.devices().map_err(failed)?)),
        Command::Watch => {
            client.subscribe().map_err(failed)?;
            eprintln!("Watching {endpoint} for devices arriving and leaving; Ctrl-C stops.");
            loop {
                println!(
                    "{}",
                    output::event_line(&client.next_event().map_err(failed)?)
                );
            }
        }
        Command::Version | Command::Help => unreachable!("handled in main"),
    }
    Ok(())
}
