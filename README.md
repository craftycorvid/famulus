# Famulus

[![CI](https://github.com/craftycorvid/famulus/actions/workflows/ci.yml/badge.svg)](https://github.com/craftycorvid/famulus/actions/workflows/ci.yml)

Famulus configures gaming peripherals across brands: DPI, polling rate, sidetone, EQ, battery
and sleep timers, with profiles that switch automatically per game. Think OpenRGB, but for
everything that isn't RGB.

**Status: early.** A Python/GTK prototype works with Logitech and SteelSeries devices on Linux.
The cross-platform app is being rebuilt in Rust: a small background daemon, a CLI, and a Slint
UI, for Linux, macOS and Windows. The daemon has its device core: drivers plug into it, and
`famulusctl` reads and changes settings through it. No driver for real hardware has landed yet
(SteelSeries and Logitech are next), so for now `famulusd --demo` serves three demo devices. The
decisions and roadmap are in the [design plan](docs/DESIGN.md).

| Path | What's there |
|---|---|
| [`apps/`](apps/) | Rust programs: `famulusd` (daemon and tray), `famulusctl` (CLI) and `famulus` (UI) |
| [`crates/`](crates/) | Libraries: `model` (settings types), `ipc` (protocol and transport), `hid` (enumeration, hotplug and device transports), `drivers` (the driver API and the demo driver) |
| [`docs/DESIGN.md`](docs/DESIGN.md) | Decisions, architecture and roadmap |
| [`docs/specs/`](docs/specs/) | One spec per piece of work |
| [`prototype/`](prototype/) | The Python/GTK prototype, kept as a reference ([README](prototype/README.md)) |
| [`scripts/verify.sh`](scripts/verify.sh) | The checks CI runs: licence headers, formatting, lints, tests |
| [`scripts/macos/`](scripts/macos/) | Build, sign, notarize and package `Famulus.app` ([guide](docs/release/macos.md)) |
| [`tools/`](tools/) | `budget` (idle memory and CPU against per-OS budgets), `bundle` (lays out `Famulus.app`) and `fixtures` (prototype reference data) |

## Building

```sh
cargo build              # rust-toolchain.toml selects the pinned Rust version
scripts/verify.sh        # the same checks CI runs on Linux, macOS and Windows
```

On Linux the build needs udev and fontconfig headers (`libudev-dev` and `libfontconfig1-dev` on
Debian and Ubuntu). To try it:

```sh
cargo run -p famulusd -- --demo &   # the daemon with three demo devices, and a tray icon if there's a tray
cargo run -p famulus                # the window
```

`famulusctl` talks to the daemon from a terminal (`famulusctl --help` lists the value forms):

```sh
famulusctl list                                # the devices
famulusctl show superlight                     # a device's settings: by id, id prefix or name
famulusctl set superlight report_rate 500      # change one
famulusctl set arctis equalizer 0=3,9=-2       # keys left out keep their value
famulusctl watch                               # events as they happen
famulusctl probe                               # JSON about interfaces and devices, for bug reports
```

The daemon keeps the values it re-applies in `devices.json`, in `~/.config/famulus` (Linux),
`~/Library/Application Support/boo.corvid.famulus` (macOS) or `%APPDATA%\famulus` (Windows);
`FAMULUS_CONFIG_DIR` puts it elsewhere. With `--demo` and no `FAMULUS_CONFIG_DIR`, nothing is
written. Without `--demo`, `famulusd --record <dir>` records each claimed interface's HID traffic;
recordings can contain serial numbers, so read one before sharing it.

## Licence

Copyright © 2026 the Famulus contributors.

Famulus is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, either version 3
of the License, or (at your option) any later version (`GPL-3.0-or-later`). It is distributed
WITHOUT ANY WARRANTY; see [LICENSE](LICENSE) for the full text.
