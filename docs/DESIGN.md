# Famulus: decisions and plan

*Draft, 2026-12-04. `prototype/README.md` describes the Python prototype; this document describes the full app.*

## 1. Summary

Famulus configures gaming peripherals across brands: DPI, polling rate, sidetone, EQ, battery,
sleep timers and onboard profiles, with profiles that switch automatically per game.

The Python/GTK prototype in this repository proved the approach on real Logitech and SteelSeries
hardware. The full app keeps the prototype's shape: one service owns all device access, and the UI
only renders generic setting descriptions. It is rebuilt in Rust as three programs:

- **famulusd**, a small daemon that always runs.
- **famulus**, a Slint UI that runs only while its window is open.
- **famulusctl**, a command-line client.

Releases come to Linux first, then macOS (signed), then Windows.

## 2. Goals and non-goals

**Goals**

- Configure the non-RGB settings of mice, headsets and keyboards from the most common brands,
  starting with brands that already have open-source implementations.
- Per-game profiles that switch automatically.
- The same features on Linux, macOS and Windows.
- Stay running in the background without affecting games: a few MB of memory, no CPU use when
  idle, and no device traffic during gameplay apart from profile switches.

**Deferred:** RGB lighting, game controllers, Windows code signing.

**Out of scope by policy:** firmware updates; reading, hooking or injecting into game processes;
synthetic input such as software macros (anti-cheat risk).

## 3. Decisions

### Decided (2026-12-04)

**D1. Licence: GPL-3.0-or-later.**
- This lets us port code from:
  - Solaar, OpenRazer and OpenRGB (GPL-2.0-or-later)
  - HeadsetControl (GPL-3.0)
  - libratbag (MIT)
  - rivalcfg (WTFPL)
  - MPL-2.0 SDKs
- Code from GPL-2.0-only projects can't be ported. As far as we checked, that includes ckb-next,
  so those protocols get reimplemented from documentation and observed device behaviour.
- Some binaries end up GPL-3.0 in practice, and that's fine:
  - files ported from GPL-3.0-only sources (HeadsetControl);
  - the UI, which links Slint under its GPL-3.0-only option.

  Our own files stay GPL-3.0-or-later.
- Every ported file keeps its original copyright notice and says where it came from.
- `LICENSE` and SPDX headers were added in M0.
- This is a reading of the licences, not legal advice.

**D2. Stack: Rust for the daemon, CLI and UI; Slint for the UI.**
- Rust gives the smallest resident footprint (no garbage collector or VM) and good cross-platform
  HID access (hidapi), in one language across all components.
- Slint draws its own widgets, so the UI looks and behaves the same on all three OSes. It is light,
  Rust-native, and its GPL-3.0 option fits D1.
- Because the UI is a separate process, the toolkit can be swapped later without touching the daemon.

**D3. Scope: RGB lighting and game controllers are deferred.**
- Lighting may later come through OpenRGB's SDK server rather than our own drivers.
- Clarified at the M1 brainstorm: fixed lighting settings that come with a device's definition,
  such as the zone colours and effects rivalcfg sets on SteelSeries mice, are in from M1. Lighting
  effect engines, per-key lighting and OpenRGB-style control stay deferred.
- Settled for Logitech in [specs/2026-12-06-m1-logitech.md](specs/2026-12-06-m1-logitech.md):
  Solaar's zone effects (feature `0x8070`) are in, as the new `effect` kind. Per-key lighting stays
  deferred, and so does Solaar's software RGB control (feature `0x8071`), which takes the LEDs from
  the firmware and needs a power manager in the daemon to dim them.

**D4. Platform order: Linux, then macOS, then Windows.**
- Linux is the development platform, and the reference hardware is on it.
- macOS builds are signed and notarized from the first release; an Apple Developer account is available.
- Windows ships unsigned at first. SmartScreen will warn on first run, which is accepted for now.
- Windows still builds and runs tests in CI from M0, so platform abstractions don't quietly become
  Linux-specific.

**D5. Architecture: always-on daemon, on-demand UI, CLI, all talking over a local socket.**
- Section 5 has the details.

### Proposed defaults (to confirm when they become relevant)

- **P1. IPC:** JSON-RPC 2.0, one message per line, over a Unix socket (Linux/macOS) or named pipe
  (Windows), accessible only to the current user. This keeps the prototype's message shapes and is
  easy to debug and script.
- **P2. Driver model:** native Rust drivers for complex protocols, plus declarative device
  definitions (TOML, compiled into the binary) for simple ones (section 7.3).
- **P3. Prototype:** lives in `prototype/` (moved there in M0). It is frozen except for generating golden test
  vectors and serving as a reference while porting.
- **P4. Resource budget:** an idle `famulusd` stays within these, measured by `tools/budget` after
  15 s to settle, over a 10 s window. CI enforces them on every pull request
  (`tools/budget/budgets.toml`). Measured in M0 with the release profile and the tray:

  | OS | Resident | Private | Idle CPU per 10 s | Idle wake-ups per 10 s | Measured |
  |---|---:|---:|---:|---:|---|
  | Linux | ≤ 10 MiB | ≤ 4 MiB | ≤ 20 ms | ≤ 10 | 5.9 MiB / 1.2 MiB / 0 ms / 0 with five interfaces open (5.1 / 0.5 on CI) |
  | macOS | ≤ 64 MiB | ≤ 16 MiB | ≤ 20 ms | not counted | 41.7 MiB / 9.4 MiB / 0 ms on CI; resident is mostly shared AppKit pages, private is `phys_footprint` |
  | Windows | ≤ 20 MiB | ≤ 4 MiB | ≤ 20 ms | not counted | 11.1 MiB / 1.9 MiB / 0 ms on CI |

  With M1's drivers and all the reference hardware connected (the Aerox 9, the DEX's receiver and
  the headset; no tray), the release daemon idles at 6.0 MiB / 1.7 MiB / 0 ms / 0 on Linux.

  The UI isn't budgeted yet. With the default software renderer, M0's window idled at 20 MiB
  resident and 3.3 MiB private on Linux (section 5.4). M2's UI shell, with each demo device's page
  opened once, idles at 41.4 MiB resident and 4.0 MiB private, with 0 ms CPU and 0 wake-ups in
  10 s (release build, 8 threads, sampled as `tools/budget` does). Most of the growth is shared,
  not the window's own: 18.0 MiB of the resident memory is softbuffer's frame buffer, shared with
  the compositor, which grows with the window's size and the display's scale, and 11.6 MiB is the
  binary's own pages.
- **P5. Device safety:**
  - Never write to device flash during profile switches.
  - Only send commands defined for that exact device.
  - Back up onboard profiles before editing them.
  - No firmware updates.
- **P6. No telemetry.** Device probe reports are generated locally and shared only if the user chooses to.
- **P7. Own configuration:** files in each OS's standard config directory. Settings from rivalcfg
  are imported once; Solaar's aren't (below). Famulus never writes to either's files; the prototype
  did, through Solaar's config.
  - rivalcfg's import is done ([specs/2026-12-05-m1-steelseries.md](specs/2026-12-05-m1-steelseries.md)):
    the first time a SteelSeries mouse appears, its values in rivalcfg's `<vid>_<pid>.device.json`
    become last-written values, never sent to the mouse.
  - Solaar's settings aren't imported ([specs/2026-12-06-m1-logitech.md](specs/2026-12-06-m1-logitech.md)):
    Logitech devices can be read, so the device already says what's set. Importing would only seed
    values for Famulus to re-apply, writing to the device values it never wrote. Famulus never
    reads or writes Solaar's files.
  - TOML for files people edit: preferences, and M3's profiles.
  - JSON for state the daemon writes (`devices.json`: last-written and re-applied values), because
    setting values can be null and TOML has no null. Decided in
    [specs/2026-12-05-m1-device-core.md](specs/2026-12-05-m1-device-core.md).
- **P8. Identifiers:** the app ID and macOS bundle ID is `boo.corvid.famulus`, under the
  maintainer's domain (chosen at the M0 review, in place of spec 3's first choice,
  `io.github.craftycorvid.Famulus`, before any build shipped). Signed helpers append `.famulusd`
  and `.famulusctl`. It must not change after the first public release: a changed bundle ID loses
  users' permission grants and preferences.

## 4. Baseline (measured 2026-12-04, CachyOS, Linux 7.3)

| What | Resident memory | Notes |
|---|---|---|
| Prototype UI (Python, GTK 4) | 83 MB | 30 MB of it private to the process, 20 threads |
| Prototype device service (Python, Solaar, rivalcfg) | 90 MB | 58 MB private. Solaar's library loads GTK 3 libraries when imported |
| Native idle loop (C, hidapi + libudev) | **3.1 MB** | 0.66 MB private, 1 thread, 0.0% CPU, with 9 Logitech/SteelSeries vendor interfaces open, blocked waiting for hotplug events |

- The dev machine's Wayland compositor (umbriel) exposes `zwlr_foreign_toplevel_manager_v1`, which
  reports the focused window, and `ext_foreign_toplevel_list_v1`. Focus-based game detection works there.
- Appendix B describes how these numbers were measured.

## 5. Architecture

```
famulusd   (always running; idle within the P4 budgets: Linux ≤ 10 MiB, no CPU)
 ├─ HID transport: hidapi on all three OSes; native hotplug events on each OS
 ├─ device manager: discovery, "is it really online?" checks, state cache, re-apply on reconnect
 ├─ drivers: native (HID++, headsets, Razer…) + declarative device definitions
 ├─ profile engine + game detection (one adapter per OS / desktop)
 ├─ tray / menu-bar icon, low-battery notifications, start at login
 └─ IPC server: local socket, JSON-RPC 2.0, pushes events to subscribers
famulus      Slint UI. Started from the tray, menu or a launcher; one window per user, and it
             exits when its window closes.
famulusctl   CLI: list, show, get/set, watch, probe. Also the main tool for hardware testing.
```

### 5.1 Proposed workspace layout

```
Cargo.toml              workspace
crates/
  model/                setting kinds, devices, battery, profiles (serde types)
  ipc/                  protocol types, JSON-RPC framing, socket / named-pipe transport
  hid/                  hidapi transport, per-OS hotplug, fake and replay transports for tests
  devicedb/             declarative device definitions (TOML) compiled into the binary
  drivers/              logitech/ (HID++), steelseries/, headsets/, … + engine for devicedb devices
  profiles/             profile store and rule engine
  focus/                per-OS foreground-app and game detection
apps/
  famulusd/             daemon, tray, notifications, autostart
  famulusctl/           CLI
  famulus/              Slint UI
tools/
  rivalcfg-import/      converts rivalcfg device profiles into devicedb TOML
  golden/               produces golden byte vectors from reference implementations
prototype/              the current Python/GTK prototype (reference only)
```

### 5.2 Settings model (carried over from the prototype)

- **Setting kinds:** `toggle`, `choice`, `range`, `multi_range` (EQ bands), `choice_map` (DPI X/Y,
  lift-off distance and button mappings), `dpi_presets`, `color`, `action`, `text`, and, new in
  M1, `gradient`: a steady `"#rrggbb"`, or `{"duration": <ms>, "stops": [[<position>, "#rrggbb"], …]}`,
  with the duration bounded by `minimum` and `maximum` and the stops by `max_items`. New in
  m1-logitech, `effect`: `{"effect": <id>, "<parameter>": <value>, …}`, with the spec's `effects`
  listing each effect and its parameters (a colour, a range or a choice, with defaults where
  Solaar has them).
- **Shared choices:** a `choice_map` key with no entry in `key_choices` takes its choices from
  `choices`, so a key-remapping setting lists Solaar's 2,211 actions once rather than per key.
- **Groups:** Performance, Audio, Lighting, Power, Buttons & Scrolling, Other.
- **`readable`:** false when the device can't report the value back (SteelSeries mice). The UI then
  shows the last value written and says so.
- **`locked_by` / `unlocked_values`:** another setting currently overrides this one. Example: an
  active Logitech onboard profile locks DPI and report rate.
- **New: `persistence`:** whether a write is `volatile` (device RAM), `flash` (survives power-off)
  or `host` (Famulus re-applies it on reconnect). Profile switching uses this (section 8).
- **New: `role`:** a semantic tag such as `dpi`, `polling_rate`, `sidetone` or `battery`, for views
  across devices and for quick controls in the tray.
- **New: `default`:** what the device starts with, where its definition knows it. `famulusctl`
  merges a map's keys left out over it when nothing has been written, and `show` prints it. It is
  never shown as the current value: a never-written setting may have been set by other software.

### 5.3 IPC sketch

- **Requests:** `devices.list`, `device.snapshot`, `setting.read`, `setting.write`, `profiles.*`,
  `rules.*`, `events.subscribe`.
- **Events:** `device.added`, `device.removed`, `device.online`, `battery.changed`,
  `setting.changed`, `profile.activated`.
- **Versioning:** the first message is a version handshake. Protocol 1, the first to carry
  settings, is specified in [specs/2026-12-05-m1-device-core.md](specs/2026-12-05-m1-device-core.md).
- **Endpoints:**
  - Linux: `$XDG_RUNTIME_DIR/famulus/famulusd.sock`, in a directory only the user can access (mode 0700).
  - macOS: a socket in the per-user `$TMPDIR`.
  - Windows: `\\.\pipe\famulusd-<user SID>`, with an access list limited to that user.
  - The UI's own endpoint, for one window per user, is the daemon's with `-ui` appended
    (section 5.4).

### 5.4 Runtime (settled by the M0 spike)

The runtime spike ([specs/2026-12-05-m0-runtime-spike.md](specs/2026-12-05-m0-runtime-spike.md))
chose and measured these:

- **Threads, no async runtime.** `famulusd` uses plain threads and `std::sync::mpsc` channels:
  - The **core thread** owns all state and blocks on one event channel. A hotplug signal starts a
    250 ms quiet period, then one re-enumeration and diff. With nothing happening it has no timers.
  - **IPC:** one accept thread, plus a reader and a writer thread per client.
  - **Hotplug:** one watcher thread per OS, each only signalling "something changed": a udev
    `hidraw` monitor blocked in `poll(2)` (Linux); IOKit matching notifications for `IOHIDDevice` on
    their own run loop, which opens nothing and so never prompts for Input Monitoring (macOS);
    `CM_Register_Notification`, called back on the thread pool (Windows).
  - The **main thread** runs the tray's loop: a channel (Linux), an accessory `NSApplication` with
    no Dock icon (macOS), a `GetMessageW` loop (Windows).

  Idle, the daemon doesn't wake up at all: 0 voluntary context switches in 10 s on Linux, with the
  tray and five interfaces open.
- **IPC v0:** JSON-RPC 2.0, one object per line, over `interprocess` local sockets. `hello`
  (protocol version check), `devices.list`, `events.subscribe`, then `device.added` /
  `device.removed`. `FAMULUS_SOCKET` overrides the endpoint; a second daemon exits with "already
  running".
- **Endpoints:** Linux `$XDG_RUNTIME_DIR/famulus/famulusd.sock` and macOS
  `$TMPDIR/famulus/famulusd.sock`, each in a 0700 directory. Windows
  `\\.\pipe\famulusd-<user SID>` with the DACL `D:P(A;;GA;;;<user SID>)`.
- **Interfaces:** one per OS path (Linux and macOS list every top-level collection under the same
  path), with the id `vvvv:pppp:<interface>` plus a path hash only where needed.
- **Tray:** `tray-icon` 0.28 on all three OSes, using its `ksni` backend on Linux
  (StatusNotifierItem over D-Bus; no GTK). Without a tray (none available, or `--no-tray`) the
  daemon logs one line and carries on.
- **Priority:** nice 10 on Linux and macOS (plus the utility QoS class on macOS);
  `BELOW_NORMAL_PRIORITY_CLASS` and EcoQoS on Windows.
- **UI:** Slint 1.19 with the winit backend and the **software renderer by default**. Idle on
  Linux it uses 20.0 MiB resident and 3.3 MiB private, against femtovg's 124.4 and 20.6 MiB (the
  GL driver alone maps about 100 MiB). femtovg stays built in for now (`SLINT_BACKEND=winit-femtovg`).
- **Release profile:** fat LTO, one codegen unit, `panic = "abort"`, stripped. Against Cargo's
  default release profile: `famulusd` is 2.7 MB instead of 11.8 MB and idles at 5.9 MiB resident
  instead of 7.4 MiB.
- **Pinned for idleness:** `blocking` stays below 1.7.0 (cargo-deny bans 1.7.0 and later). In
  1.7.0 an idle pool thread never exits and wakes every 500 ms, and zbus, under the Linux tray and
  Slint's accessibility support, starts one.

The M1 device core ([specs/2026-12-05-m1-device-core.md](specs/2026-12-05-m1-device-core.md))
adds a **worker thread per claimed interface**. It runs the driver's session beside the device
manager's half that has to talk to the device: current values, write checks, and re-applying
stored values when a device comes online. A reader thread per interface forwards input reports
from a second handle. The core thread stays the only owner of shared state: it gives devices their
ids, routes requests to workers (answering -32016 after 10 s), and writes `devices.json` a quiet
second after the last accepted value. `famulusd --demo` runs three demo devices through the same
path; idle it still doesn't wake up (0 wake-ups in 10 s on Linux, 6.0 MiB resident).

The M2 UI shell ([specs/2026-12-07-m2-ui-shell.md](specs/2026-12-07-m2-ui-shell.md)) adds the
window's side:
- **One connection, pipelined.** A `session` thread owns the window's connection. It sends
  `events.subscribe` and `devices.list` without waiting, then each snapshot, read and write the
  window asks for, matching replies to requests by id. A `session-reader` thread feeds replies and
  events into the same channel. One connection keeps a snapshot and an event about the same
  setting in the daemon's order. A lost connection fails every outstanding request, then the
  window offers "Try again".
- **The view on the UI thread.** The devices, the shown page and its rows are plain data on the
  UI thread, where the user's edits and the session's updates (posted with
  `upgrade_in_event_loop`) both arrive. Nothing polls. Rendering keeps the list models for the
  window's life and changes only the rows that changed.
- **One window per user.** The first `famulus` listens on the UI's own endpoint: the daemon's with
  `-ui` appended (`famulusd.sock-ui`, `\\.\pipe\famulusd-<user SID>-ui`, or
  `$FAMULUS_SOCKET-ui`), in the same 0700 directory or under the same DACL. A later `famulus`
  sends it `window.show` and exits; the running one shows, raises and focuses its window where
  the OS allows (on Wayland, without an activation token, it may only ask for attention). The
  tray's "Open Famulus…" goes through the same path.

## 6. Memory and game performance

The daemon is the only part that stays resident, so it carries the budget. Rules:

1. **React to events; don't poll.**
   - Hotplug: a udev netlink monitor (Linux), `CM_Register_Notification` (Windows), IOKit
     matching notifications (macOS).
   - Focus changes and device notifications (HID++ connection and battery events) are also events.
   - The only timer is a battery check every few minutes, for devices that don't report battery themselves.
2. **Keep device traffic out of gameplay.**
   - While a game has focus, only the profile switch talks to devices.
   - Battery checks are postponed until the game loses focus, unless the device pushes updates itself.
3. **No flash wear.** Profile switches use volatile writes, or switch between onboard profile slots.
   They never save to device memory.
4. **Low priority.** The daemon runs at reduced priority on each OS:
   - Linux: nice level.
   - Windows: `BELOW_NORMAL` priority plus EcoQoS power throttling.
   - macOS: the utility QoS class.

   It also lets the OS group its wake-ups together (timer coalescing).
5. **Nothing heavy in the daemon:** no GUI toolkit or web view. The device database is compact
   static data, and driver state exists only for devices that are plugged in.
6. **Running in the background is optional.** The daemon is only needed for game profiles, battery
   alerts and re-applying `host` settings. Users who need none of these can turn it off.
7. **Measured, not assumed.** A CI job on each OS (`tools/budget`, since M0) starts the release
   daemon, connects a subscribed client, lets it settle, and fails if memory or CPU use exceeds the
   P4 budget. CI machines have no devices; fake devices arrive with M1's replay transport. macOS is
   higher than Linux because a menu-bar item needs AppKit.

## 7. Device support

### 7.1 Open-source sources (checked 2026-12-04)

| Project | Licence (how verified) | Covers | Use in Famulus |
|---|---|---|---|
| Solaar | GPL-2.0-or-later (source headers) | Logitech HID++ 1.0/2.0: receivers, mice, keyboards, newer headsets (including the "Centurion" protocol) | Port the HID++ core |
| libratbag | MIT (GitHub) | Gaming mice; device files: Logitech 76, ASUS 23, SteelSeries 10, Sinowealth 4, Glorious 3, Roccat 3, others | Port drivers; reuse device data |
| rivalcfg | WTFPL (package metadata) | SteelSeries mice, 76 USB IDs | Convert automatically into devicedb |
| HeadsetControl | GPL-3.0 (README, LICENSE) | Headsets; device files: Logitech 16, SteelSeries 13, HyperX 7, Corsair 4, Sony 4, Jabra 4, Audeze 3, Roccat 2, Plantronics 2, EPOS/Sennheiser 2, Razer 1, others | Port per device family |
| OpenRazer | GPL-2.0-or-later (SPDX headers) | Razer, 284 device configs | Port the protocol (DPI, polling, battery, idle) |
| OpenRGB | GPL-2.0+ (GitLab metadata; check headers before porting) | Lighting for very many devices | Deferred (D3); possible SDK interop later |
| ckb-next | GPL-2.0 (LICENSE; no "or later" grant in the sources checked) | Corsair keyboards and mice | Reimplement; do not port |
| Wooting SDKs | MPL-2.0 | Wooting analog keyboards | Use or port |
| vial-gui | GPL-2.0 (GitHub; headers not checked) | VIA/Vial keyboard protocol | Implement the protocol; check headers before porting |
| dualsensectl | GPL-2.0 (GitHub) | DualSense | Deferred (controllers) |

Device counts are files in each project's device directory. One file can cover several models.

### 7.2 Rollout

| Wave | Brands / families | Main source |
|---|---|---|
| M1 | Logitech mice, receivers and HID++ headsets; SteelSeries mice | Solaar, libratbag, rivalcfg |
| 1 | Headsets: SteelSeries Arctis, HyperX, Corsair, Sony, Jabra, Audeze, Roccat, EPOS… | HeadsetControl |
| 2 | Razer | OpenRazer |
| 3 | ASUS ROG, Glorious/Sinowealth, Roccat mice | libratbag |
| 4 | Wooting; VIA/Vial keyboards | Wooting SDKs, VIA protocol |
| 5 | Corsair keyboards and mice | Reimplementation |

Generic fallbacks that cover devices from any brand:

- Battery for any Bluetooth device through the standard Bluetooth Battery Service.
- Sidetone on many USB headsets, which expose it as a plain "mic playback" audio mixer control.

Brands with no open implementation:

- Many newer brands configure devices from a web page (WebHID), so the protocol is visible in the
  page's JavaScript.
- The rest need USB captures of the vendor's software.

### 7.3 Declarative device definitions

Many devices are just "send these bytes, encode the value like this". That is exactly how rivalcfg
describes its mice, so those devices become data instead of code (M1's
[SteelSeries spec](specs/2026-12-05-m1-steelseries.md)):

- `tools/rivalcfg-import` generates one TOML file per mouse in `crates/devicedb/devices/`, from
  rivalcfg 4.17.0. A mouse's wired and 2.4 GHz profiles share a file.
- `crates/devicedb`'s build script checks the files and compiles them into static tables, so `toml`
  is a build dependency only, never one of the daemon's.
- Encoding and decoding ("codecs") are implemented once in Rust (`crates/drivers`, `steelseries`)
  and referenced by name. `tools/golden` checks them against rivalcfg's bytes (section 10).

Abbreviated from the Aerox 9's file:

```toml
# Generated by tools/rivalcfg-import from rivalcfg 4.17.0: devices/aerox9_wireless_wired.py,
# devices/aerox9_wireless_wireless.py. rivalcfg is by Fabien Loison and contributors, WTFPL. Don't
# edit by hand.

sources = ["devices/aerox9_wireless_wired.py", "devices/aerox9_wireless_wireless.py"]

[[model]]
key = "aerox-9-wireless"        # the device id is steelseries:aerox-9-wireless
name = "SteelSeries Aerox 9 Wireless"
support = "verified"            # verified | reported | untested (section 10)
usb = { wired = ["1038:185a"], "2.4 GHz" = ["1038:1858"] }

[connection.wired]
interface = 3
save = { command = [0x11, 0x00] }    # writes to flash, 2 s after the last write
battery = { command = [0x92], response_length = 2, codec = "steelseries.battery_v1" }

[connection."2.4 GHz"]
interface = 3
readback = 64                        # each write waits for a 64-byte answer
save = { command = [0x51, 0x00] }
battery = { command = [0xD2], response_length = 2, codec = "steelseries.battery_v1" }

[[setting]]
id = "polling_rate"
label = "Polling rate"
description = "Set polling rate (Hz)"
kind = "choice"
group = "performance"
role = "polling_rate"
unit = " Hz"
default = 1000
command = { wired = [0x2B], "2.4 GHz" = [0x6B] }
choices = [
  { value = 125, label = "125 Hz", bytes = [0x03] },
  { value = 250, label = "250 Hz", bytes = [0x02] },
  { value = 500, label = "500 Hz", bytes = [0x01] },
  { value = 1000, label = "1000 Hz", bytes = [0x00] },
]
codec = { name = "choice" }

[[setting]]
id = "sleep_timer"
label = "Sleep timer"
description = "Set the IDLE time before the mouse goes to sleep mode (minutes, 0 = disable)"
kind = "range"
group = "power"
role = "sleep_timer"
unit = " min"
default = 5
range = [0, 20, 1]
command = { wired = [0x29], "2.4 GHz" = [0x69] }
codec = { name = "range", length = 3, output = [0, 1200000, 60000] }
```

SteelSeries mice can't report their settings, so every one of their settings is write-only (its
`readable` is false) and the daemon shows the last value written.

Protocols that need discovery or state get native drivers: HID++ (features are discovered at
runtime, receivers, notifications), Razer, and most headset protocols.

### 7.4 Brand notes learned from the prototype

**Logitech**
- Famulus's HID++ software ID is `0x0C`. Solaar uses `0x0B`, G HUB `0x0D`, OpenRGB `0x07`,
  LGSTrayEx `0x0A`, device firmware `0x0F` and the Linux kernel `0x01`, so a reply meant for any of
  them is never taken as Famulus's.
- Claim interfaces from the tables (a receiver, or a device with a USB ID), not by usage page.
  Linux's `hid-logitech-dj` gives each paired device a hidraw node of its own with HID++
  collections (`046d:40b8` for the DEX), and claiming it would put a second session on the mouse.
  Windows gives the short and long HID++ collections a path each, so there the driver claims
  nothing yet.
- A device counts as online only after a real feature request succeeds. A headset's USB dongle
  answers pings while the headset itself is off.
- If a device was probed while unreachable, rebuild its state from scratch when it comes back.
  Solaar caches feature tables, and a probe that fails leaves its device object unusable.
- In On-Board mode, gaming mice reject host DPI and report-rate writes. The PRO X 2 DEX returned
  HID++ errors 2 and 5. Model this with `locked_by` and explain it in the UI.
- Save a value only after the device accepts it. Solaar records the attempted value first.

Found on the reference hardware (M1, [m1-logitech](specs/2026-12-06-m1-logitech.md) criterion 11):
- The DEX keeps a report rate per connection. The extended report rate's read takes the
  connection, `00` wired or `01` wireless; Solaar 1.1.20 sends none, which reads the wired rate.
  Famulus asks for the connection in use.
- Over its cable the DEX is `046d:c0a0`, HID++ 4.2 on interface 2, with its features at the same
  indexes. That ID is in neither Solaar's table nor its wired ranges, so Famulus lists it.
- The DEX drops its link when it sleeps, and the receiver says so; moving it brings the link back.
  It forgets host mode when it sleeps or is switched off, and comes back in onboard mode with
  Profile 1, so host values are re-applied at every wake. At each link-up it sends two `0x1D4B`
  reconnections, each read again, and on every change it broadcasts its DPI (`0x2202`) and report
  rate (`0x8061`). Solaar ignores those broadcasts, and so does Famulus.
- The headset's feature set is version 0, and reports every feature's version as 0. The root
  reports the real ones (`0x1F20` is version 4, so it has auto-off), as Solaar's lookups by ID
  find.
- The headset's own `0x1F20` events say when it's switched off (no measurement) and on (a
  measurement). While it's off, the dongle answers discovery for it, and refuses setting reads and
  battery polls with error 5. A headset off when the daemon starts is found by the next poll: its
  events name a feature index, which isn't known until discovery succeeds.
- The kernel's `hid-logitech-hidpp` pings each device with software ID 1 when its link comes up.
  Replies to other programs reach every open handle, and HID++ 1.0 register replies carry no
  software ID; Famulus passes them over. Mouse movement doesn't reach the receiver's HID++ node.

**SteelSeries**
- Mouse settings can't be read back; keep a last-written cache and say so in the UI.
- A wireless mouse that doesn't answer, because it's switched off or out of range, has no battery
  level. Treat that as unknown, not 0%. (The prototype's note said "while asleep", but the Aerox 9's
  dongle answers for a sleeping mouse.)
- The Aerox 9's dongle answers `40 ff`, and drops the command, when it can't reach the mouse: for
  1.2 to 1.8 s after a polling-rate change, and while the mouse is switched off. rivalcfg doesn't
  notice. Famulus resends for up to 3 s while the mouse is online; longer than that, the mouse is
  off.
- The save command writes to flash. The daemon sends it 2 s after the last write (and on quit), so
  a burst of writes saves once. Never use it for profile switches.

## 8. Game-specific profiles

### 8.1 Model

- A **profile** stores only the device settings it changes, layered over a base profile.
- **Device identity:** devices are keyed by brand and model (`logitech:pro-x-2-dex`), with `#2` for
  a second identical device. Serial numbers aren't used: they would spread into probe reports and
  shared profiles. A profile applies to every device of a model.
- **Rules** map a game to a profile, matching on any of:
  - Steam app ID
  - executable name or path
  - window app ID or class
- **Precedence:**
  - Rules have priorities.
  - A default profile applies when nothing matches.
  - The tray can pin a profile manually, which overrides rules.

```toml
[[profile]]
name = "Souls games"

[profile.settings."logitech:pro-x-2-dex"]
onboard_profiles = 0                 # host mode, so DPI is not locked by the onboard profile
dpi_extended = { X = 1600, Y = 1600 }

[profile.settings."steelseries:aerox-9-wireless"]
polling_rate = 1000

[[rule]]
profile = "Souls games"
when = { steam_app_id = 1245620 }    # ELDEN RING
priority = 10
```

### 8.2 Applying a profile

- **Diff-based:** only values that differ from the device's current state are written.
- **Debounced:** a profile applies after about 0.5 s of stable focus, so alt-tab, overlays and
  launcher windows don't cause flicker.
- **Revert:** when the game loses focus, the previous profile can be restored. This is configurable
  per profile.
- **Storage:** settings marked `persistence = flash` are applied as volatile writes where the device
  supports that, or by switching onboard profile slots. If neither is possible, the UI warns that
  this setting can't follow profiles.

### 8.3 Detecting the game

| Platform | Focus detection | Launch fallback |
|---|---|---|
| Windows | `SetWinEventHook(EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT)`, then the process path via `QueryFullProcessImageNameW`. If anti-cheat blocks that, a process snapshot gives the exe name | Steam's `RunningAppID` registry value, watched with `RegNotifyChangeKeyValue` |
| macOS | `NSWorkspace.didActivateApplicationNotification` | Steam's registry file (to verify on macOS) |
| Linux: wlroots-style compositors (umbriel, sway, Hyprland, labwc…) | `zwlr_foreign_toplevel_manager_v1` activated state | Steam `registry.vdf` (`RunningAppID`) via inotify; GameMode D-Bus signals |
| Linux: KDE Plasma | Small KWin script that reports window activation over D-Bus | Same as above |
| Linux: GNOME | Needs a GNOME Shell extension; Solaar ships one for the same reason | Same as above |
| Linux: X11 | `_NET_ACTIVE_WINDOW` property-change events | Same as above |

- Steam games under Proton/XWayland typically report the window class `steam_app_<AppID>`, which
  maps straight to the Steam library.
- **Game picker:** read installed-game lists so users choose a game instead of an executable:
  - Steam (`libraryfolders.vdf`, `appmanifest_*.acf`) first.
  - Then Heroic and Lutris (Linux), and Epic and GOG.
- **Anti-cheat safety:**
  - No injection and no synthetic input.
  - No reading game memory.
  - No process handles beyond "query limited information".
  - Windows hooks are out-of-context only.

## 9. Platform integration

| Concern | Linux | macOS | Windows |
|---|---|---|---|
| Device access | hidraw; udev rules generated from devicedb (`TAG+="uaccess"`), in `dist/linux/70-famulus.rules`: one per USB ID, for the SteelSeries mice and Logitech's receivers, USB devices and Solaar's two wired ranges | IOHIDManager via hidapi. Keyboard-class devices may trigger the Input Monitoring permission prompt | Vendor HID collections (the OS blocks mouse/keyboard input collections, which we don't need) |
| Hotplug | udev netlink monitor | IOKit matching notifications for `IOHIDDevice` (opens nothing, so no permission prompt) | `CM_Register_Notification` |
| Tray | StatusNotifierItem over D-Bus (tray-icon's `ksni` backend). GNOME needs the AppIndicator extension; fallback is notifications plus the UI | `NSStatusItem` (tray-icon) | `Shell_NotifyIcon` (tray-icon) |
| Notifications | `org.freedesktop.Notifications` | `UNUserNotificationCenter` | Windows toast notifications |
| Start at login | systemd user unit or XDG autostart | `SMAppService` (login item) | `HKCU\…\Run` |
| Packaging | AUR first; then .deb/.rpm, AppImage, Flatpak (users install the udev rules separately) | Signed and notarized universal DMG; Homebrew cask | Unsigned zip / installer at first |
| Updates | Package manager | In-app updater (signed) | Later |

Crates chosen in M0:

- **HID:** `hidapi` 2.6 with `macos-shared-device`, so vendor apps keep working alongside us.
- **Hotplug:** `udev` 0.9 (Linux), `objc2-io-kit` and `objc2-core-foundation` (macOS), and
  `windows-sys` 0.61 (Windows; also used for the pipe's security descriptor and the priority calls).
- **IPC:** `interprocess` 2.4, with `serde` / `serde_json`.
- **Tray:** `tray-icon` 0.28 everywhere, using its `ksni` backend on Linux, which brings `zbus`.
  `objc2-app-kit` and `dispatch2` run the macOS main loop.
- **UI:** `slint` 1.19.
- **Tools:** `toml`, for budget files and devicedb's build script and tests; never in the daemon's
  runtime dependencies.

Still to choose when needed: `notify-rust` or an equivalent for notifications (M2).

Vendor software (G Hub, Synapse, iCUE, SteelSeries GG) can overwrite our settings. The daemon
detects these programs and warns instead of fighting them.

## 10. Testing and safety

- **Golden byte tests.**
  - rivalcfg's fake device records the exact bytes it would send. `tools/golden/rivalcfg.py` runs
    it for every connection and setting of every mouse, writing
    `crates/drivers/tests/golden/rivalcfg-4.17.0.json`, and our drivers must produce identical
    bytes.
  - `tools/golden/solaar.py` runs Solaar 1.1.20's own code (its `Device` and `Receiver`, discovery,
    setting templates and notification handling) against a scripted HID++ endpoint. It records
    each request and reply, and what Solaar makes of them, in
    `crates/drivers/tests/golden/solaar-1.1.20.json`: discovery, each battery source and receiver
    family, connection and setting notifications, and every ported setting class's build, reads
    and writes. The Logitech driver must send the same requests and make the same of the replies.
  - HeadsetControl's test suite will be mined the same way (wave 1).
- **Fake and replay transports:** the UI and daemon can be tested without hardware, like the
  prototype's `--demo` mode. Recorded traffic from real devices becomes regression tests.
- **CI on Linux, macOS and Windows:** build, lint, tests, and the memory/CPU budget test (section 6).
- **Hardware coverage:** `famulusctl probe` writes a report (descriptors, discovered features,
  responses) that users can attach to an issue. Each devicedb entry carries a support level:
  - `verified`: tested on reference hardware (so far the Aerox 9 Wireless, the Lightspeed receiver,
    the PRO X 2 DEX and the PRO X Wireless headset);
  - `reported`: known to work, either with the project its definition comes from, whose bytes
    Famulus is tested to match (every other rivalcfg mouse, and every Solaar receiver and device),
    or from a user's probe report;
  - `untested`: neither.

  Untested devices will sit behind an "experimental" switch. Every M1 definition is `verified` or
  `reported`, so the switch waits for the first `untested` definition.
- **Safety policy:** see P5.

## 11. Roadmap

Effort assumes one experienced developer working full time. Ranges are rough.

### M0: Foundations (1–2 weeks)
M0 is delivered as three specs:
1. Repository, Rust workspace and CI on three OSes:
   [specs/2026-12-05-m0-repo-workspace-ci.md](specs/2026-12-05-m0-repo-workspace-ci.md).
2. Runtime spike: daemon, hotplug, tray, IPC v0, a Slint window, and budgets from measurements:
   [specs/2026-12-05-m0-runtime-spike.md](specs/2026-12-05-m0-runtime-spike.md). Its results are
   in section 5.4 and P4.
3. macOS release pipeline: app ID, app bundle, Developer ID signing and notarization:
   [specs/2026-12-05-m0-macos-release.md](specs/2026-12-05-m0-macos-release.md), with the
   maintainer's steps in [release/macos.md](release/macos.md).

- Move the prototype to `prototype/`. Add `LICENSE` (GPL-3.0) and SPDX headers. Create the Cargo workspace.
- CI on all three OSes.
- IPC v0 types, derived from the prototype's `famulus/wire.py`.
- Spike:
  - Daemon skeleton with hidapi enumeration, hotplug and tray icon on Linux and macOS, with memory measured.
  - Windows compiles, with hotplug working.
  - A Slint window on all three OSes.
  - Choose the app ID (P8) and dry-run the macOS signing and notarization pipeline.
- **Exit criteria:**
  - Budgets set from real measurements.
  - CI green on three OSes.
  - A signed, notarized macOS test build.

### M1: Core daemon, Logitech and SteelSeries (6–10 weeks)
M1 is delivered as three specs:
1. Device core: the driver API, device manager, state store, IPC protocol 1, `famulusctl`
   commands, and `famulusd --demo`:
   [specs/2026-12-05-m1-device-core.md](specs/2026-12-05-m1-device-core.md).
2. SteelSeries: the devicedb engine and the rivalcfg import:
   [specs/2026-12-05-m1-steelseries.md](specs/2026-12-05-m1-steelseries.md).
3. Logitech: everything HID++: [specs/2026-12-06-m1-logitech.md](specs/2026-12-06-m1-logitech.md).

- **Device manager:** hotplug, the online check, state cache, re-applying `host` settings, event push.
- **Logitech HID++:**
  - Solaar's 25 receivers: Unifying, Bolt, Lightspeed, Nano and 27 MHz. The dev machine has only
    Lightspeed, so the others are ported from Solaar and tested against its recorded traffic. They
    are `reported`, since Famulus matches Solaar's bytes for them.
  - Devices on their own USB interface: headsets, and Solaar's wired ranges.
  - Feature discovery, and battery from every source Solaar reads.
  - 50 of Solaar 1.1.20's 92 setting classes: DPI and report rate, onboard profiles, sidetone, EQ
    and auto-off, key remapping, gestures, backlights, zone effects and the rest. Left out: the
    26 that need Centurion, the 8 that send a device's input to Solaar's rules (the diverts and
    wheel modes), Solaar's 7 for software RGB control, and per-key lighting.
  - Connection, battery and setting-change notifications.
  - Not in M1: Logitech's newer "Centurion" headset protocol (headset wave 1), HID++ over
    Bluetooth (no Bluetooth reference device), pairing, editing onboard profiles' contents,
    importing Solaar's settings, and Logitech on Windows.
- **SteelSeries:** the devicedb engine, the rivalcfg import (all 76 USB IDs, lighting settings
  included; see D3), battery, and the last-written cache.
- **famulusctl:** `list`, `show`, `get`, `set`, `watch`, `probe`.
- Golden tests against rivalcfg and Solaar.
- **Exit criteria:**
  - Everything the prototype does works through famulusctl on Linux and macOS with the reference hardware.
  - Windows builds and passes tests.

### M2: UI and desktop integration (4–6 weeks)
M2 is delivered as five specs:
1. UI shell: the window, device pages with a tab per group, the simple setting kinds, writes and
   their errors, and one window per user:
   [specs/2026-12-07-m2-ui-shell.md](specs/2026-12-07-m2-ui-shell.md).
2. UI editors: `multi_range`, `choice_map` (with a searchable list for key remapping),
   `dpi_presets`, `color`, `gradient` and `effect` (`m2-ui-editors`).
3. Tray and notifications: the icon, a status menu, low-battery notifications and the
   preferences file, and an activation token so that "Open Famulus…" raises the window on Wayland
   (`m2-tray-notifications`).
4. Lifecycle: clean shutdown on SIGTERM and at logout, start at login, and what the window does
   when `famulusd` isn't running (`m2-lifecycle`).
5. Release 0.1: the AUR package, the DMG, the Windows zip, third-party licence notices and the
   release workflow (`m2-release`).

Decided at the M2 brainstorm (2026-12-07):
- Windows 0.1 supports SteelSeries only. Logitech on Windows stays out, for M1's reason (section
  7.4), and gets a spec of its own later.
- The tray menu shows status only: each device with its battery and online state, "Open
  Famulus…" and Quit. Quick controls by `role` wait for M3's profile switcher.
- Detecting vendor software (section 9) isn't in M2; 0.1's release notes name it as a limitation.

- **Slint UI:** device list, pages generated from setting kinds, locks, write-only notes, battery.
  Ships its own icons, because icon themes name battery icons differently.
- Tray / menu-bar icon, low-battery notifications, start at login.
- **Packaging:**
  - AUR package with the generated udev rules.
  - Signed and notarized DMG.
  - Unsigned Windows zip.
- **Exit criteria:** release 0.1 (preview).

### M3: Game profiles (4–6 weeks)
- Profile store, rule engine, diff-based apply, debounce, revert, manual pin from the tray.
- **Focus adapters, in this order:**
  1. wlr-foreign-toplevel (the dev machine)
  2. macOS
  3. X11
  4. KDE
  5. Windows
  6. GNOME extension
- **Launch fallbacks:** Steam `RunningAppID`, GameMode.
- **Game library import:** Steam first, then Heroic/Lutris, Epic and GOG.
- **UI:** profile and rule editors.
- **Exit criteria:** release 0.2.

### M4 onward: brand waves (about 2–4 weeks each)
Run the waves in section 7.2 in order. Add the generic Bluetooth battery and USB sidetone fallbacks
along the way.

### Later
- RGB through OpenRGB interop.
- Game controllers.
- Windows code signing and auto-update.
- Flatpak.
- Logitech receiver pairing.
- Logitech on Windows.
- Detecting vendor software and warning about it (section 9).
- Onboard profile and button-mapping editors.

### Timeline

| Release | Approximate time from start |
|---|---|
| 0.1: Logitech + SteelSeries on Linux and macOS; SteelSeries on Windows, unsigned | 3–4.5 months |
| 0.2: plus game profiles | 4–6 months |
| Broad brand coverage | 9–12+ months |

Contributors can add simple devices as data (section 7.3), which should speed up the long tail.

## 12. Risks and open questions

- **Wayland focus detection** differs per compositor. GNOME needs an extension, and a Flatpak
  sandbox would restrict it further. Launch-based fallbacks reduce the impact.
- **Vendor software** may overwrite settings. We detect it and warn.
- **macOS permissions:** Input Monitoring prompts for keyboard-class devices; the hardened runtime
  is required for notarization.
- **Unsigned Windows builds** get SmartScreen warnings, and possibly antivirus false positives, for
  a background program that watches the foreground window.
- **Bluetooth:** access to vendor HID interfaces over Bluetooth on macOS and Windows is unverified.
  M1 doesn't cover it: there is no Bluetooth reference device.
- **Hardware we don't own** depends on community probe reports and support levels.
- **Licensing details:** check each file's header before porting. OpenRGB was checked only through
  GitLab metadata; vial-gui and dualsensectl only through GitHub metadata.
- **Logitech's newer headset protocol ("Centurion",** present in Solaar 1.1.20): decided at the M1
  brainstorm, it belongs in headset wave 1, not M1.

## Appendix A: Reference hardware on the dev machine

| Device | Connection | Notes |
|---|---|---|
| Logitech PRO X 2 DEX | Lightspeed receiver (046d:c54d), HID++ 4.2; over its cable 046d:c0a0 | Extended DPI (0x2202), extended report rate (0x8061, one rate per connection), onboard profiles (0x8100), unified battery (0x1004). Ships in On-Board mode, which locks DPI and report rate, and returns to it when it sleeps |
| Logitech PRO X Wireless Gaming Headset | USB dongle (046d:0aba), HID++ 4.2 | Equalizer (0x8310), sidetone (0x8300), ADC measurement (0x1F20 version 4: battery voltage and auto-off), behind a version 0 feature set. The dongle answers pings and discovery while the headset is off |
| SteelSeries Aerox 9 Wireless | 2.4 GHz dongle (1038:1858); wired mode 1038:185a | rivalcfg profile; settings are write-only; battery is readable |

Also connected, for when scope widens (D3): a Glorious GMMK V2 96 keyboard (320f:504b) and a Valve
Steam Controller puck (28de:1304).

## Appendix B: How the baseline was measured

- **Prototype:** `python -m famulus` was run against real hardware in a headless GTK display
  (Broadway). `VmRSS` and `RssAnon` were read from `/proc/<pid>/status` after about 12 seconds.
- **Native idle loop:** a C program linked against `libhidapi-hidraw` and `libudev`:
  - opens every Logitech and SteelSeries interface with a vendor-defined usage page;
  - subscribes to `hidraw` udev events;
  - blocks in `poll()`.

  Its memory was read the same way after 3 seconds. CPU was sampled with `ps` after 8 seconds.
  The program is read-only and sends nothing to the devices.
- **Compositor protocols:** listed from the Wayland registry with `WAYLAND_DEBUG=1`.

## Appendix C: Sources

- Solaar: https://github.com/pwr-Solaar/Solaar
- libratbag: https://github.com/libratbag/libratbag
- rivalcfg: https://github.com/flozz/rivalcfg
- HeadsetControl: https://github.com/Sapd/HeadsetControl
- OpenRazer: https://github.com/openrazer/openrazer
- OpenRGB: https://gitlab.com/CalcProgrammer1/OpenRGB
- ckb-next: https://github.com/ckb-next/ckb-next
- Wooting analog SDK: https://github.com/WootingKb/wooting-analog-sdk
- Vial: https://github.com/vial-kb/vial-gui
- dualsensectl: https://github.com/nowrep/dualsensectl
- Slint (licence options): https://github.com/slint-ui/slint/blob/master/LICENSE.md
