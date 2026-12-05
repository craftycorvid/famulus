# Famulus

[![CI](https://github.com/craftycorvid/famulus/actions/workflows/ci.yml/badge.svg)](https://github.com/craftycorvid/famulus/actions/workflows/ci.yml)

Famulus configures gaming peripherals across brands: DPI, polling rate, sidetone, EQ, battery
and sleep timers, with profiles that switch automatically per game. Think OpenRGB, but for
everything that isn't RGB.

**Status: early.** A Python/GTK prototype works with Logitech and SteelSeries devices on Linux.
The cross-platform app is being rebuilt in Rust: a small background daemon, a CLI, and a Slint
UI, for Linux, macOS and Windows. So far they find supported Logitech and SteelSeries
interfaces and follow them as they come and go; they don't change settings yet. The decisions
and roadmap are in the [design plan](docs/DESIGN.md).

| Path | What's there |
|---|---|
| [`apps/`](apps/) | Rust programs: `famulusd` (daemon and tray), `famulusctl` (CLI) and `famulus` (UI) |
| [`crates/`](crates/) | Libraries: `model` (settings types), `ipc` (protocol and transport), `hid` (enumeration and hotplug) |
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
cargo run -p famulusd &        # the daemon, with a tray icon if the desktop has a tray
cargo run -p famulusctl list   # the supported interfaces it found
cargo run -p famulus           # the window
```

## Licence

Copyright © 2026 the Famulus contributors.

Famulus is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, either version 3
of the License, or (at your option) any later version (`GPL-3.0-or-later`). It is distributed
WITHOUT ANY WARRANTY; see [LICENSE](LICENSE) for the full text.
