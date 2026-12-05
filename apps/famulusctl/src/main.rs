// SPDX-License-Identifier: GPL-3.0-or-later
//! famulusctl, the Famulus command-line client.
//!
//! Exit codes: 0 on success, 1 when the daemon can't be reached, or it or a
//! device refuses; 2 for usage errors, which include values the setting
//! doesn't accept and a `<dev>` that matches more than one device.

mod output;
mod select;
mod values;

use crate::select::Miss;
use crate::values::Input;
use famulus_ipc::{Client, ClientError, Endpoint};
use famulus_model::{Kind, SettingSpec, Snapshot};
use serde_json::{Map, Value, json};
use std::io::{ErrorKind, Write};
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
  keys         key=value,... (keys left out keep their value, or the default)
  DPI presets  400,800,1600
  color        #rrggbb, or off where allowed
  gradient     #rrggbb, or <ms>ms <position>%:#rrggbb,...
               e.g. 1000ms 0%:#ff0000,50%:#0000ff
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
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let s = |arg: &&str| arg.to_string();
    Some(match args.as_slice() {
        ["status"] => Command::Status,
        ["list"] => Command::List,
        ["watch"] => Command::Watch,
        ["show", device] => Command::Show { device: s(device) },
        ["get", device, setting] => Command::Get {
            device: s(device),
            setting: s(setting),
        },
        ["set", device, setting, rest @ ..] => Command::Set {
            device: s(device),
            setting: s(setting),
            value: match rest {
                [] => Input::Nothing,
                ["--json", json] => Input::Json(s(json)),
                ["--json"] => return None,
                [text] => Input::Text(s(text)),
                _ => return None,
            },
        },
        ["probe"] => Command::Probe { device: None },
        ["probe", device] => Command::Probe {
            device: Some(s(device)),
        },
        ["--version" | "-V"] => Command::Version,
        ["--help" | "-h"] => Command::Help,
        _ => return None,
    })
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
        Command::Version => say(concat!("famulusctl ", env!("CARGO_PKG_VERSION"), "\n")),
        Command::Help => say(&format!("{USAGE}\n\n{VALUES}\n")),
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
    let (mut client, hello) = Client::connect(&endpoint, "famulusctl").map_err(|e| Failure {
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
    // The daemon's own messages say what went wrong; anything else names it.
    let failed = |e: ClientError| Failure {
        code: 1,
        message: match e {
            ClientError::Rpc(e) => format!("famulusctl: {}", e.message),
            e => format!("famulusctl: famulusd at {endpoint}: {e}"),
        },
    };
    match command {
        Command::Status => say(&format!(
            "{} {} (protocol {}) at {endpoint}\n",
            hello.daemon, hello.version, hello.protocol
        )),
        Command::List => say(&output::table(&client.devices().map_err(failed)?)),
        Command::Show { device } => {
            let id = find(&mut client, &device, failed)?;
            say(&output::show(&client.snapshot(&id).map_err(failed)?));
        }
        Command::Get { device, setting } => {
            let id = find(&mut client, &device, failed)?;
            let snapshot = client.snapshot(&id).map_err(failed)?;
            let spec = setting_spec(&snapshot, &setting)?;
            let value = client.read(&id, &setting).map_err(failed)?;
            say(&format!("{}\n", values::text(spec, &value)));
        }
        Command::Set {
            device,
            setting,
            value,
        } => {
            let id = find(&mut client, &device, failed)?;
            let snapshot = client.snapshot(&id).map_err(failed)?;
            let spec = setting_spec(&snapshot, &setting)?;
            let value =
                values::parse(spec, &value, snapshot.values.get(&setting)).map_err(|why| {
                    Failure {
                        code: 2,
                        message: format!(
                            "famulusctl: {} can't be set to that: {why}\n{} accepts {}",
                            spec.label,
                            spec.id,
                            output::accepts(spec)
                        ),
                    }
                })?;
            let written = client.write(&id, &setting, value).map_err(failed)?;
            if spec.kind != Kind::Action {
                say(&format!(
                    "{id} {setting} = {}\n",
                    values::text(spec, &written)
                ));
            }
        }
        Command::Watch => {
            client.subscribe().map_err(failed)?;
            eprintln!("Watching {endpoint} for device events; Ctrl-C stops.");
            loop {
                let event = client.next_event().map_err(failed)?;
                say(&format!("{}\n", output::event_line(&event)));
            }
        }
        Command::Probe { device: None } => {
            let interfaces = client.interfaces().map_err(failed)?;
            let mut devices = Map::new();
            for device in client.devices().map_err(failed)? {
                let report = match client.probe(&device.info.id) {
                    Ok(report) => report,
                    Err(ClientError::Rpc(e)) => json!({"error": e.message}),
                    Err(e) => return Err(failed(e)),
                };
                devices.insert(device.info.id, report);
            }
            print_json(&json!({"interfaces": interfaces, "devices": devices}));
        }
        Command::Probe {
            device: Some(device),
        } => {
            let id = find(&mut client, &device, failed)?;
            print_json(&client.probe(&id).map_err(failed)?);
        }
        Command::Version | Command::Help => unreachable!("handled in main"),
    }
    Ok(())
}

/// The id of the one device `query` means.
fn find(
    client: &mut Client,
    query: &str,
    failed: impl Fn(ClientError) -> Failure,
) -> Result<String, Failure> {
    let devices = client.devices().map_err(failed)?;
    match select::select(&devices, query) {
        Ok(device) => Ok(device.info.id.clone()),
        Err(Miss::Nothing) => Err(Failure {
            code: 1,
            message: format!(
                "famulusctl: no device matches {query:?}; `famulusctl list` shows them"
            ),
        }),
        Err(Miss::Ambiguous(candidates)) => {
            let mut message = format!("famulusctl: {query:?} matches more than one device:");
            for device in candidates {
                message += &format!("\n  {}  {}", device.info.id, device.info.name);
            }
            Err(Failure { code: 2, message })
        }
    }
}

fn setting_spec<'a>(snapshot: &'a Snapshot, setting: &str) -> Result<&'a SettingSpec, Failure> {
    snapshot
        .settings
        .iter()
        .find(|s| s.id == setting)
        .ok_or_else(|| {
            let ids: Vec<&str> = snapshot.settings.iter().map(|s| s.id.as_str()).collect();
            Failure {
                code: 1,
                message: format!(
                    "famulusctl: {} has no setting {setting:?}; it has {}",
                    snapshot.status.info.name,
                    ids.join(", ")
                ),
            }
        })
}

fn print_json(value: &Value) {
    say(&format!(
        "{}\n",
        serde_json::to_string_pretty(value).expect("JSON values serialize")
    ));
}

/// Writes to stdout. When the reader has gone (`famulusctl probe | head -1`)
/// there's nobody left to tell, so the program just ends.
fn say(text: &str) {
    let mut out = std::io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::BrokenPipe => std::process::exit(0),
        Err(e) => {
            eprintln!("famulusctl: can't write the output: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
