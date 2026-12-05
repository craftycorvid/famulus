# Famulus

[![CI](https://github.com/craftycorvid/famulus/actions/workflows/ci.yml/badge.svg)](https://github.com/craftycorvid/famulus/actions/workflows/ci.yml)

Famulus configures gaming peripherals across brands: DPI, polling rate, sidetone, EQ, battery
and sleep timers, with profiles that switch automatically per game. Think OpenRGB, but for
everything that isn't RGB.

**Status: early.** A Python/GTK prototype works with Logitech and SteelSeries devices on Linux.
The cross-platform app is being rebuilt in Rust: a small background daemon, a CLI, and a Slint
UI, for Linux, macOS and Windows. The daemon has its device core: drivers plug into it, and
`famulusctl` reads and changes settings through it. SteelSeries mice work (see below); Logitech is
next. `famulusd --demo` serves three demo devices to try it without hardware. The decisions and
roadmap are in the [design plan](docs/DESIGN.md).

| Path | What's there |
|---|---|
| [`apps/`](apps/) | Rust programs: `famulusd` (daemon and tray), `famulusctl` (CLI) and `famulus` (UI) |
| [`crates/`](crates/) | Libraries: `model` (settings types), `ipc` (protocol and transport), `hid` (enumeration, hotplug and device transports), `devicedb` (device definitions, compiled into tables), `drivers` (the driver API, the demo driver and SteelSeries) |
| [`dist/linux/`](dist/linux/) | `70-famulus.rules`, the udev rules that let you open supported mice |
| [`docs/DESIGN.md`](docs/DESIGN.md) | Decisions, architecture and roadmap |
| [`docs/specs/`](docs/specs/) | One spec per piece of work |
| [`prototype/`](prototype/) | The Python/GTK prototype, kept as a reference ([README](prototype/README.md)) |
| [`scripts/verify.sh`](scripts/verify.sh) | The checks CI runs: licence headers, formatting, lints, tests |
| [`scripts/macos/`](scripts/macos/) | Build, sign, notarize and package `Famulus.app` ([guide](docs/release/macos.md)) |
| [`tools/`](tools/) | `budget` (idle memory and CPU against per-OS budgets), `bundle` (lays out `Famulus.app`), `fixtures` (prototype reference data), `rivalcfg-import` (generates the SteelSeries definitions) and `golden` (rivalcfg's bytes for the golden tests) |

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

## SteelSeries mice

Every mouse rivalcfg 4.17.0 supports works: 65 models over 76 USB IDs, generated from
[rivalcfg](https://github.com/flozz/rivalcfg)'s definitions, with tests that Famulus sends the same
bytes. The Aerox 9 Wireless is tested on real hardware; the rest are marked `reported`. A mouse
with both a cable and a 2.4 GHz dongle is one device, such as `steelseries:aerox-9-wireless`,
whichever way it's connected.

```sh
famulusctl show aerox                    # settings, what each accepts, and defaults
famulusctl set aerox polling_rate 500
famulusctl set aerox sensitivity 400,800,1600
famulusctl set aerox z1_color '#ff8000'
famulusctl set rival buttons_mapping button6=pageup              # other buttons keep their value
famulusctl set rival logo_color '1000ms 0%:#ff0000,50%:#0000ff'  # a gradient
```

The last two are for a Rival 310: the Aerox 9 has neither buttons nor gradients in rivalcfg.

SteelSeries mice can't report their settings, so Famulus shows the last value it wrote. Each change
is saved to the mouse's memory 2 s after the last one. Battery is shown where the mouse reports it,
and is unknown while a wireless mouse sleeps.

**Linux: the udev rules.** To open a mouse without root, install the rules once (packages will do
this later):

```sh
sudo cp dist/linux/70-famulus.rules /etc/udev/rules.d/
sudo udevadm control --reload && sudo udevadm trigger
```

They give the logged-in user access to the supported mice only, one rule per USB ID, not to every
SteelSeries device. rivalcfg's own rules work too.

**Coming from rivalcfg.** The first time Famulus sees a mouse, it imports that mouse's values from
rivalcfg's settings (`~/.config/rivalcfg`, or under `$XDG_CONFIG_HOME`) as its last-written
values. It sends nothing to the mouse for that, imports only once per mouse, and never writes
rivalcfg's files. Values it can't convert are skipped, with a line in the daemon's log. Nothing is
imported with `--demo`.

## Licence

Copyright © 2026 the Famulus contributors.

Famulus is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, either version 3
of the License, or (at your option) any later version (`GPL-3.0-or-later`). It is distributed
WITHOUT ANY WARRANTY; see [LICENSE](LICENSE) for the full text.
