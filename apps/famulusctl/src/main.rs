// SPDX-License-Identifier: GPL-3.0-or-later
//! famulusctl, the Famulus command-line client.
//!
//! Exit codes: 0 on success, 1 when the daemon can't be reached, or it or a
//! device refuses; 2 for usage errors, which include values the setting
//! doesn't accept and a `<dev>` that matches more than one device.

mod output;
mod select;
mod values;

use crate::values::Input;
use famulus_ipc::{Client, ClientError, Endpoint};
use std::io::ErrorKind;
use std::process::ExitCode;

const USAGE: &str = "usage: famulusctl <command>

  status                         the daemon's version and endpoint
  list                           the devices
  show <dev>                     a device's settings and values
  get <dev> <setting>            read a setting from the device
  set <dev> <setting> [<value>]  change a setting; --json <value> takes JSON
  watch                          print events as they happen
  probe [<dev>]                  JSON about interfaces and devices, for bug reports
  --version | --help

<dev> is a device's id, the start of one, or part of its name.";

const VALUES: &str = "Values:
  toggle       on, off, true, false, 1 or 0
  choice       the value, or its label
  range        an integer
  keys         key=value,... (keys left out keep their value)
  DPI presets  400,800,1600
  color        #rrggbb, or off where allowed
  action       none";

#[derive(Debug, PartialEq)]
enum Command {
    Status,
    List,
    Show {
        device: String,
    },
    Get {
        device: String,
        setting: String,
    },
    Set {
        device: String,
        setting: String,
        value: Input,
    },
    Watch,
    Probe {
        device: Option<String>,
    },
    Version,
    Help,
}

fn parse(args: &[String]) -> Option<Command> {
    let _ = args;
    todo!("parse")
}

/// Why a command failed, and how to exit.
struct Failure {
    code: u8,
    message: String,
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
        Command::Help => println!("{USAGE}\n\n{VALUES}"),
        command => {
            if let Err(failure) = talk(command) {
                eprintln!("{}", failure.message);
                return ExitCode::from(failure.code);
            }
        }
    }
    ExitCode::SUCCESS
}

/// Runs a command that needs the daemon.
fn talk(command: Command) -> Result<(), Failure> {
    let endpoint = Endpoint::from_env().map_err(|e| Failure {
        code: 1,
        message: format!("famulusctl: no endpoint: {e}"),
    })?;
    let (client, hello) = Client::connect(&endpoint, "famulusctl").map_err(|e| Failure {
        code: 1,
        message: match e {
            ClientError::Io(e)
                if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) =>
            {
                format!("famulusctl: famulusd isn't running (nothing at {endpoint})")
            }
            e => format!("famulusctl: can't talk to famulusd at {endpoint}: {e}"),
        },
    })?;
    let _ = (client, hello, command);
    todo!("talk")
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
