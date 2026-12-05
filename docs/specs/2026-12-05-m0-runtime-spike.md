# M0 spec 2: runtime spike

*Spec, 2026-12-05. Second of the three M0 specs in `docs/DESIGN.md`. It builds on spec 1 (the
repository, workspace and CI). Spec 3 (macOS release pipeline) bundles what this spec builds.
Written and implemented without a separate approval round, at the user's request: everything in M0
is reviewed together at the end of the milestone.*

## Problem statement

The design rests on claims that nothing in Rust has tested yet:

- an always-on daemon can stay within a few MB and use no CPU while idle on all three OSes;
- hotplug can be event-driven everywhere;
- a tray icon, a local IPC channel and a Slint UI fit that budget;
- the prototype's setting model maps onto Rust types.

Budget P4 in the design plan is "≤ 10 MB on Linux, others from M0 measurements". It has no
numbers for macOS and Windows and no test enforcing it. Every M1 driver will be built on whatever
threading model, IPC framing and platform glue we choose now. Those choices should come from
running code and measurements rather than from guesses.

## Approach

### Shape

Seven workspace members. Library crates go in `crates/`, which the workspace globs; programs go in
`apps/` and `tools/`.

| Member | Package | Role |
|---|---|---|
| `crates/model` | `famulus-model` | The prototype's setting model as serde types; HID interface descriptions |
| `crates/ipc` | `famulus-ipc` | Protocol v0 messages, line framing, endpoint naming, local-socket transport, a blocking client |
| `crates/hid` | `famulus-hid` | Enumeration of supported HID interfaces, set diffing, one hotplug watcher per OS |
| `apps/famulusd` | `famulusd` | The daemon: core loop, IPC server, tray, low priority |
| `apps/famulusctl` | `famulusctl` | CLI: `status`, `list`, `watch` |
| `apps/famulus` | `famulus` | Slint UI: lists devices live from the daemon |
| `tools/budget` | `famulus-budget` | Starts the daemon, idles it, measures memory and CPU, checks budgets |

### Threads, not async

The daemon uses plain threads and `std::sync::mpsc` channels. It has no async runtime of its own.

- **Core thread.** Owns all state: the HID API handle, open device handles, the device map and
  subscribers. It blocks on one channel of `CoreEvent`s: hotplug trigger, client request, client
  gone, quit.
  - A hotplug trigger starts a 250 ms quiet period, done with `recv_timeout`, that absorbs the
    burst of events one plug-in produces.
  - Then it re-enumerates, diffs against the previous set, opens or closes handles, and sends
    `device.added` / `device.removed` to subscribers and the device count to the tray.
  - With nothing happening, it has no timeouts and does no polling.
- **IPC.** One accept thread. Each client gets a reader thread (parses lines into core events) and
  a writer thread (drains that client's outgoing channel).
- **Main thread.** Runs the platform loop that owns the tray:
  - macOS: `NSApplication` with the accessory activation policy, so there's no Dock icon.
  - Windows: a `GetMessageW` loop.
  - Linux: a loop that runs closures posted by the core thread. The ksni tray backend brings its
    own D-Bus worker thread.

  Core-to-tray updates are closures posted to the main thread:
  - macOS: `dispatch2` main queue.
  - Windows: a channel plus `PostThreadMessageW(WM_APP)`.
  - Linux: a channel.

Why threads: the event rate is a handful per hour. Blocked threads cost no CPU and only a few
touched stack pages. The platform glue (AppKit, Win32 messages, IOKit run-loop sources) is
callback- or loop-based anyway. Nothing here needs cancellation beyond process exit.

### IPC protocol v0

- **Framing and endpoints.**
  - One JSON-RPC 2.0 object per line (UTF-8, `\n`-terminated), in both directions.
  - Endpoints (P1/§5.3 of the design):
    - Linux: `$XDG_RUNTIME_DIR/famulus/famulusd.sock`.
    - macOS: `$TMPDIR/famulus/famulusd.sock`.

    The `famulus/` directory is created with mode 0700.
  - Windows: `\\.\pipe\famulusd-<user SID>`, with the DACL `D:P(A;;GA;;;<user SID>)` so only that
    user can open it. (Not `OW`, owner rights: an elevated process's objects are owned by the
    Administrators group, so `OW` would mean something else exactly when it matters.)
  - The `FAMULUS_SOCKET` environment variable overrides the endpoint (a path, or a pipe name on
    Windows). Tests and the budget tool use it.
- **Single instance.** If the endpoint answers, `famulusd` exits with status 1 and the message
  "already running". A stale Unix socket file is replaced.
- **Methods.**
  - `hello {client, protocol}` returns `{daemon, version, protocol}`. A protocol mismatch returns
    error `-32001`.
  - `devices.list` returns `[HidInterface]`.
  - `events.subscribe` returns `true`. From then on the daemon sends the notifications
    `device.added {device}` and `device.removed {id}`.
- **Errors.** Malformed lines get JSON-RPC parse error `-32700`. Unknown methods get `-32601`.
  Either way the connection stays open.
- **`HidInterface`:** `{id, vendor_id, product_id, interface_number, usage_page, usage,
  manufacturer, product}`.
  - `id` is `vvvv:pppp:<n>`, where `<n>` is the interface number. If two interfaces share it, a
    short hash of the OS path is appended. Serial numbers are not exposed in v0.
  - One OS path is one interface. Linux (hidraw) and macOS list each top-level collection of an
    interface separately, all under that interface's path; it is reported once, as its first
    supported collection. Windows gives each collection a path of its own, so there each
    collection is an interface. (Found with the reference hardware: the receiver was listed three
    times with one id.)

### Setting model types

`famulus-model` also defines `Kind`, `Group`, `Choice`, `SettingSpec`, `BatteryState` and
`Battery`. They serialize to exactly the JSON that the prototype's `famulus/wire.py` produces:

- `spec_to_wire` and `battery_to_wire`;
- `[[value, label], …]` pairs for choices and keys;
- `Group` by enum name.

Setting values are `serde_json::Value`.

- **Proof.** `tools/fixtures/export_prototype.py` imports the prototype's `wire.py` and demo
  backend, without modifying them, and writes `crates/model/tests/fixtures/prototype_demo.json`.
  A Rust test deserializes every spec and battery from it and re-serializes them to the identical
  JSON value.
- The daemon doesn't use these types yet. M1 does.

### HID enumeration and hotplug

- **Enumeration.** `hidapi` 2.6. Features:
  - default C backends;
  - `macos-shared-device`, so devices are never opened exclusively and G Hub or SteelSeries GG
    keep working.
- **Supported interface.** Vendor `0x046D` (Logitech) or `0x1038` (SteelSeries), with a
  vendor-defined usage page (≥ `0xFF00`). The daemon opens each supported interface and holds the
  handle while the device is present. It never writes to it in this spec. Holding the handles
  makes the memory numbers realistic: on macOS, hidapi starts a thread per open device.
- **Hotplug watchers.** They only signal "something changed"; the core re-enumerates.
  - **Linux:** a `udev` monitor on subsystem `hidraw`, blocking in `poll(2)` on its own thread.
  - **macOS:** IOKit `IOServiceAddMatchingNotification` for `IOHIDDevice`, first-match and
    terminated, with the notification port's run-loop source on a dedicated thread's own run
    loop, so `famulus-hid` doesn't depend on the daemon's main loop (or its tray). Unlike
    `IOHIDManagerOpen`, this opens no devices, so it can't trigger the Input Monitoring prompt.
  - **Windows:** `CM_Register_Notification` for `GUID_DEVINTERFACE_HID` interface arrival and
    removal. The callback runs on a thread-pool thread and sends to the core channel.
- **Diffing** is a pure function from (old set, new set) to (added, removed). It is unit-tested
  independently of the OS.

### Tray

- **Library:** `tray-icon` 0.28 on all OSes. On Linux it uses its `ksni` feature (StatusNotifierItem
  over D-Bus), so there's no GTK or libappindicator.
- **Menu:** "Famulus" (disabled), "N devices" (disabled, updated on change), "Open Famulus…"
  (starts the `famulus` binary that sits next to `famulusd`), and "Quit". The tooltip repeats the
  device count.
- **Icon:** a 32×32 placeholder RGBA icon generated in code. No image files.
- **Failure:** if the tray can't be created (no StatusNotifierWatcher on the bus, a headless
  session, or `--no-tray`), the daemon logs one line and keeps running without it.

### Priority

The daemon lowers its own priority at start-up:

- **Linux:** `setpriority(PRIO_PROCESS, 0, 10)`.
- **macOS:** `setpriority` plus `QOS_CLASS_UTILITY` for the main and core threads.
- **Windows:** `BELOW_NORMAL_PRIORITY_CLASS` and EcoQoS (`ProcessPowerThrottling` with execution
  speed throttling on).

### CLI and UI

- **`famulusctl`:**
  - `status` prints daemon name, version and protocol.
  - `list` prints a table of supported interfaces.
  - `watch` subscribes and prints events until interrupted.
  - `--version` / `-V` are as before.
  - Exit codes: 0 on success, 1 when the daemon isn't reachable (with a one-line message), 2 for
    usage errors.
  - Hand-written argument parsing. With three verbs, clap's weight isn't justified yet.
- **`famulus`** (Slint 1.19, `slint!` macro, no build script):
  - Shows one window: a connection status line and the list of supported interfaces, updated live
    from `device.added` / `device.removed`.
  - If the daemon isn't running, it says so and offers a "Try again" button. It doesn't poll.
  - Closing the window exits the process.
  - Built with `backend-winit`, both renderers (`renderer-femtovg` and `renderer-software`) and
    `accessibility`. Both renderers stay in the binary so the budget numbers can compare them; the
    default is chosen from that measurement and recorded in `docs/DESIGN.md`.

### Measurement and budgets

`tools/budget`:

1. builds nothing itself; it runs the release `famulusd` named on its command line;
2. sets `FAMULUS_SOCKET` to a private temporary endpoint;
3. waits for `hello`, subscribes, waits 15 s to settle, then samples twice, 10 s apart. (3 s was
   too short: on the macOS CI runner, start-up work still showed as 32 ms of CPU in the window;
   after 20 s it was 0 ms, with or without the tray.)

**Per OS it reports:**

| OS | Resident | Private | CPU | Idle wake-ups |
|---|---|---|---|---|
| Linux | VmRSS | RssAnon | utime + stime | voluntary context switches across all threads |
| macOS | `proc_pid_rusage` resident size | `ri_phys_footprint` | `ri_user_time + ri_system_time` | — |
| Windows | WorkingSetSize | PrivateUsage | `GetProcessTimes` | — |

It also reports the thread count.

- **Output:** a Markdown table on stdout (and in `$GITHUB_STEP_SUMMARY` when set).
- **Options:** `--no-tray`, `--label <text>`, `--ui <famulus>` (also measures the UI with each
  renderer, for the PR's tables), `--budgets <file>`, and `--settle` / `--window <seconds>`
  (defaults 15 and 10; the tool's own tests use shorter ones).
- **Check:** compares against `tools/budget/budgets.toml` and exits 1 on any breach.
- **Budgets:** set from this spec's measurements, with headroom, and copied into the design
  plan's P4.

**Release profile** (`[profile.release]`): `opt-level = 3`, `lto = "fat"`, `codegen-units = 1`,
`panic = "abort"`, `strip = "symbols"`.

- `panic = "abort"` also means a panic in any daemon thread ends the process cleanly, instead of
  leaving a half-working daemon. The service manager restarts it (M2).
- The profile is kept only if it measures no worse than the default profile. Both numbers go in
  the PR.

### Changes to spec-1 files

- **`deny.toml`:** allow `Unlicense` (ksni), and any other licence the new dependencies need, if
  it is GPL-3.0-compatible. Each addition carries a comment naming the crate.
  - Also bans `blocking >= 1.7.0`. In 1.7.0 an idle pool thread never exits and wakes every
    500 ms; zbus starts one (under ksni and Slint's accessibility). The lock file keeps 1.6.2,
    and measured idle wake-ups went from 20 to 0 per 10 s.
- **`ci.yml`:**
  - Ubuntu gets an apt step for the build dependencies (`libudev-dev`, plus whatever Slint
    needs).
  - A new `budget` job runs on all three OSes, builds release, runs `tools/budget`, and fails on
    a breach.
- **`docs/DESIGN.md`:** P4 gets the measured budgets. §5 records the threading model, endpoints,
  tray library and UI renderer. Candidate crates are marked as chosen.

### Rejected alternatives

| Alternative | Why it lost |
|---|---|
| tokio (current-thread) runtime | Adds a runtime, and every platform callback still needs bridging. Nothing in the spike is I/O-heavy enough to need it. |
| `IOHIDManager` callbacks on macOS | Opening the manager opens matched devices. Matching Logitech or SteelSeries keyboards can trigger the Input Monitoring prompt. |
| Polling `hidapi` for hotplug | Violates the "react to events" rule (§6.1) and costs wake-ups forever. |
| Hand-written NSStatusItem / `Shell_NotifyIcon` | More unsafe code for no measured gain. tray-icon covers all three OSes, and its ksni backend avoids GTK on Linux. |
| `tray-icon`'s default Linux backend | Pulls GTK 3 and libappindicator into an always-on daemon. |
| Windows AF_UNIX sockets | Less conventional on Windows, and per-user ACLs are harder to apply than on named pipes. |
| `clap` for `famulusctl` | Three verbs and no options. Revisit in M1, when `get` and `set` take arguments. |
| Separate UI renderer binaries | Choosing the renderer at runtime (`SLINT_BACKEND=winit-software` / `winit-femtovg`) makes the comparison a one-binary measurement. |

## Scope boundaries

This spec does not:

- send any command to a device: no HID++, no rivalcfg protocols, no settings reads or writes (M1);
- add game detection, profiles, notifications, autostart or service files (M2/M3);
- bundle, sign or package anything (spec 3 and M2);
- show settings in the UI, or theme it beyond a plain list;
- define IPC authentication beyond OS permissions. Pipe-name squatting on Windows is an open
  question;
- tune for Bluetooth devices or test with them;
- run the daemon in CI with real devices (CI runners have none), or test hotplug with a physical
  unplug in CI.

## Acceptance criteria

**Workspace**

1. The workspace members are exactly the seven packages in the table above. `scripts/verify.sh`
   passes, and CI's `verify` job is green on Linux, macOS and Windows.
2. `cargo deny check licenses bans sources` passes. Every licence added to `deny.toml` has a
   comment naming the crate that needs it.

**Model and IPC**

3. The fixture test round-trips every spec and battery in `prototype_demo.json` to identical JSON.
   The fixture is regenerated by `tools/fixtures/export_prototype.py`, which runs from the
   repository root without modifying `prototype/`.
4. `famulus-ipc` has tests for: framing (split and joined lines, malformed input yields `-32700`),
   method dispatch errors (`-32601`), the `hello` protocol mismatch (`-32001`), and endpoint
   naming (`FAMULUS_SOCKET` override).
5. A client and a server talk over a real local socket in a test, on every OS in CI: `hello`,
   `devices.list` and a notification after `events.subscribe`.

**HID**

6. `famulus-hid` has unit tests for the supported-interface predicate, id derivation (including
   the path-hash disambiguation) and set diffing.
7. The hotplug watcher compiles on all three OSes (CI). On Linux it is shown working with the
   reference hardware where possible. If no device can be physically re-plugged during
   implementation, that check is recorded as pending for the user's review.

**Daemon**

8. `famulusd` starts with `--no-tray` and with the tray. A second instance exits with status 1 and
   "already running". On the Linux development machine:
   - `famulusctl status` shows the daemon;
   - `famulusctl list` shows the reference hardware's supported interfaces (vendor pages of the
     PRO X 2 DEX receiver, the PRO X headset and the Aerox 9 dongle);
   - the tray icon appears with the right device count.
9. `famulusctl` exits 1 with a one-line message when no daemon is running. Integration tests
   cover `status` and `list` against a daemon started on a private endpoint.

**UI**

10. `famulus` opens a window that lists the same interfaces as `famulusctl list`, and shows the
    "not running" state with a working "Try again" button when the daemon is down. Checked
    manually on Linux; built on all three OSes.

**Budgets and design plan**

11. `tools/budget` runs in CI on all three OSes and locally on Linux with the reference hardware.
    The PR description has the measured tables: daemon on each OS, Linux with devices, the UI
    with each renderer on Linux, and release profile against default.
12. `tools/budget/budgets.toml` holds per-OS limits for resident memory, private memory and idle
    CPU time (plus idle wake-ups on Linux). The CI `budget` job fails when one is exceeded.
13. `docs/DESIGN.md` P4 states the budgets and their measured basis. §5 states the threading model,
    endpoints and tray library, and §9's candidate crates are updated to what was chosen.

**Hygiene**

14. All new `.rs`, `.py` and `.sh` files carry the SPDX header. No `unsafe` block lacks a
    `// SAFETY:` comment (enforced by clippy).

## Open questions

- **Windows pipe squatting.** Another local user could create `famulusd-<SID>` first. Should
  clients verify the server process's owner SID (`GetNamedPipeServerProcessId`) in M1?
- **macOS tray in a LaunchAgent.** The daemon's tray needs a WindowServer connection. Spec 3
  bundles it inside `Famulus.app`. Whether `SMAppService.agent` processes get a status item
  without extra work is an M2 question.
- **Hotplug on a physical unplug** across all three OSes needs a manual check with real hardware
  on macOS and Windows: on the user's Mac and the win11 VM.
- **UI renderer default.** It will be picked from the measurement, but GPU driver memory differs a
  lot between machines. Should the user be able to switch it in settings (M2)?
