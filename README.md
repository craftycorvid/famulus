# Famulus

[![CI](https://github.com/craftycorvid/famulus/actions/workflows/ci.yml/badge.svg)](https://github.com/craftycorvid/famulus/actions/workflows/ci.yml)

Famulus configures gaming peripherals across brands: DPI, polling rate, sidetone, EQ, battery
and sleep timers, with profiles that switch automatically per game. Think OpenRGB, but for
everything that isn't RGB.

**Status: early.** A Python/GTK prototype works with Logitech and SteelSeries devices on Linux.
The cross-platform app is being rebuilt in Rust: a small background daemon, a CLI, and a Slint
UI, for Linux, macOS and Windows. The decisions and roadmap are in the
[design plan](docs/DESIGN.md).

| Path | What's there |
|---|---|
| [`apps/`](apps/) | Rust programs: `famulusd` (daemon) and `famulusctl` (CLI). Currently stubs. |
| [`docs/DESIGN.md`](docs/DESIGN.md) | Decisions, architecture and roadmap |
| [`docs/specs/`](docs/specs/) | One spec per piece of work |
| [`prototype/`](prototype/) | The Python/GTK prototype, kept as a reference ([README](prototype/README.md)) |
| [`scripts/verify.sh`](scripts/verify.sh) | The checks CI runs: licence headers, formatting, lints, tests |

## Building

```sh
cargo build              # rust-toolchain.toml selects the pinned Rust version
scripts/verify.sh        # the same checks CI runs on Linux, macOS and Windows
```

## Licence

Copyright © 2026 the Famulus contributors.

Famulus is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, either version 3
of the License, or (at your option) any later version (`GPL-3.0-or-later`). It is distributed
WITHOUT ANY WARRANTY; see [LICENSE](LICENSE) for the full text.
