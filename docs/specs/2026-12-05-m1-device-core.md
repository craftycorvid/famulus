# M1 spec 1: device core

*Spec, 2026-12-05. The first of M1's three specs (`docs/DESIGN.md`, section 11):*

1. *the device core (this spec);*
2. *SteelSeries through declarative device definitions (`m1-steelseries`);*
3. *Logitech HID++ (`m1-logitech`).*

*It builds on the M0 runtime spike: the daemon, IPC v0, HID enumeration and hotplug.*

## Problem statement

`famulusd` finds supported HID interfaces and reports them as they come and go, but it can't do
anything with a device. There is:

- no driver API;
- no idea of a device as a user sees it (a receiver interface can carry six), or of whether that
  device is online;
- no way to read or write a setting over IPC;
- nowhere to keep state.

`famulusctl` can only list interfaces.

Specs 2 and 3 need a core to plug their drivers into. Without one, each driver would build its own
online checks, value validation, caching and re-applying. The prototype taught lessons that apply
to every brand, and they need one home:

- a device is online only after a real request succeeds;
- rebuild a device's state when it comes back;
- store a value only after the device accepts it;
- battery is unknown while a device sleeps;
- show the last-written value of a write-only setting;
- an onboard profile locks other settings.

## Approach

### Devices and drivers

- **Devices, not interfaces.**
  - M0's API lists HID interfaces; M1's lists **devices**, meaning what a user thinks of as one
    mouse, headset or receiver.
  - A driver claims interfaces and reports the devices behind them: one for a SteelSeries mouse, up
    to six behind a Logitech receiver.
- **The driver API** lives in a new crate, `crates/drivers`. A `Driver` has:
  - a name (`demo`, and later `steelseries` and `logitech`);
  - `claims(&HidInterface) -> bool`;
  - `start(interface) -> Session`.

  Drivers are asked in a fixed order, and the first one that claims an interface gets it.
- **A `Session`** owns one claimed interface and the devices behind it, and runs on that interface's
  worker thread. It handles three kinds of input:
  - requests: read, write, probe (snapshots come from the device manager's cache);
  - input reports from the interface;
  - timers it asked for, such as a battery check every few minutes for a device that doesn't
    report battery changes.

  Each of its methods gets a context, `Cx`, that lends it the interface's transport for that call
  and collects what it reports:
  - a device appeared or is gone;
  - a device went online (with the values it just read) or offline;
  - battery changed;
  - a setting changed on the device itself (a DPI button, for example).

  A reply to a request is the method's return value. Driver tests hand a session a `Cx` with a fake
  or replay transport, so they need no threads.
- **Ids.**
  - Each device has an id made of its driver's name and a stable key that the driver chooses: a
    serial number where the device has one (Logitech), otherwise the USB vendor and product
    (SteelSeries). Examples: `logitech:0CBB4C34`, `steelseries:1038:1858`, `demo:mouse`.
  - If two devices present at the same time get the same id, the second gets `#2`, the third
    `#3`, and so on.
  - Stored state is keyed by this id.
- **Device info:**
  - id, name, kind (`mouse`, `keyboard`, `headset`, `receiver` or `other`) and driver name;
  - support level: `verified`, `reported` or `untested` (DESIGN section 10);
  - `via`: the receiver's device id, if there is one;
  - an ordered list of label/value pairs such as serial, firmware and protocol (the prototype's
    `info()`).

### Threads

- **Each claimed interface gets two threads:**
  - **a worker**, which runs the session and sleeps on its channel. It uses `recv()` when the
    session has no timer pending, and `recv_timeout` until the next timer when it has one.
  - **a reader**, which holds a second handle to the same interface, is blocked in `read()`, and
    forwards every input report to the worker's channel.

  Opening an interface twice works on all three OSes, and each handle gets every input report.
  `HidDevice` is `Send` but not `Sync`, so one handle can't be read on one thread and written on
  another without `unsafe`.
- **Interfaces no driver claims aren't opened** (M0 opened every supported one).
- **The core thread never blocks on a device.**
  - It passes each request to the worker with a reply address and goes on serving other clients.
  - It answers a request itself with a timeout error if the worker hasn't replied within 10 s.
    While a request is pending, the core's timer only runs until its deadline.
- **Removal.**
  - When an interface disappears, the core tells its worker to stop and drops the worker's
    channel. (The reader holds a sender to the same channel, so dropping alone wouldn't close it.)
  - The reader's `read()` fails on removal, so the reader thread ends.
  - The worker reports the devices behind the interface as gone before it exits.
- **Idle cost.** With no traffic and no timers pending, every thread is blocked, so P4's 0 wake-ups
  still hold.

### Transports

`crates/hid` gets a `Transport` trait: write a report, and wait for a report that matches with a
timeout. Reports that don't match are queued for the session as notifications. There are three
implementations:

- **`hidapi`**: the two handles and the reader thread above. Its reads take input reports from
  the worker's channel; a request that arrives while the session waits for a report is set aside
  until the session returns.
- **`fake`**: scripted exchanges for unit tests. Each step expects a report and sends replies, and
  an unexpected report fails the test.
- **`replay`**: a recording of real traffic, one JSON object per line:

  ```json
  {"t_ms": 12, "dir": "out", "data": "10ff0001"}
  ```

  `dir` is `out` or `in` and `data` is hex. Replay checks that every outgoing report matches the
  recording in order and delivers the incoming ones. Specs 2 and 3 turn their sessions with the
  reference hardware into replay tests.

`famulusd --record <dir>` writes one recording per claimed interface (`<dir>/<interface id>.jsonl`,
with each `:` of the id written as `-`, which Windows allows in file names). With `--demo` it is a
usage error: the demo has no HID traffic to record.
The first line of each recording is a header naming the interface and warning that recordings can
contain serial numbers; `famulusd --help` gives the same warning (P6: nothing is shared unless the
user chooses to share it).

### The device manager

The device manager has two halves, so the core thread never waits on a device:

- **on each worker, beside the session:** the devices' current values, write checks, and the
  online sequence below, which can take several round trips to the device;
- **on the core thread:** ids, routing requests to workers, the store, request timeouts, the
  device list and events.

- **Online state.**
  - A device is present while its interface exists. It is online only once its session says a
    real request succeeded.
  - Each time a device comes online, its session rebuilds that device's state from scratch: it
    re-reads every readable setting and the battery. Then the device manager, on the worker:
    1. re-applies the device's stored `host` values, in the order the driver lists its settings,
       so a lock's owner (such as onboard profiles) comes before the settings it locks;
    2. emits `device.online`.

    Re-applying skips a value that the device already reports, and skips settings that are
    locked at the time. A failure is logged in one line, and the stored value is kept.
  - Battery is unknown (`null`), never 0%, while a device is offline or doesn't report it.
- **Writes.**
  - The device manager checks every value against the setting's spec before the driver sees it:
    - the type for the kind;
    - choices, ranges and steps;
    - the keys of `multi_range` and `choice_map`;
    - list lengths for `dpi_presets`;
    - `#rrggbb` for colours, and null only when `allow_off` is set.

    This check is `SettingSpec::validate` in `crates/model`, and the CLI uses it too.
  - The device manager refuses a write to a setting whose `locked_by` setting holds a value outside
    `unlocked_values`.
  - Nothing is stored unless the device accepts the value. What happens to an accepted value
    depends on the setting's `persistence`:

    | `persistence` | What the device manager does |
    |---|---|
    | `host` | Stores it and re-applies it whenever the device comes online |
    | `flash` | Nothing more; the device keeps it |
    | `volatile` | Nothing more; reserved for M3's profile switches |

  - Write-only settings (`readable: false`) also keep their last-written value, whatever their
    persistence. That value is what `get` and the UI show, labelled as last written.
  - Every accepted write, and every change the device reports itself, emits `setting.changed`.
- **Errors** are JSON-RPC errors with their own codes:

  | Code | Meaning | `data` |
  |---|---|---|
  | -32010 | Unknown device | |
  | -32011 | Unknown setting | |
  | -32012 | Invalid value | the reason |
  | -32013 | Locked | `locked_by` and its current value |
  | -32014 | Device offline | |
  | -32015 | The device rejected the request or didn't answer | the driver's reason |
  | -32016 | The core's 10 s request timeout ran out | |

### The state store

- **What it holds.** For each device id: the device's name (for people reading the file), and its
  stored values (`host` values plus last-written values of write-only settings):

  ```json
  {"version": 1, "devices": {"demo:mouse": {"name": "Demo mouse", "values": {"report_rate": 500}}}}
  ```

- **Where it lives** (P7):
  - Linux: `$XDG_CONFIG_HOME/famulus/devices.json`, falling back to `~/.config/famulus/`.
  - macOS: `~/Library/Application Support/boo.corvid.famulus/devices.json`.
  - Windows: `%APPDATA%\famulus\devices.json`.
  - `FAMULUS_CONFIG_DIR` overrides the directory, as `FAMULUS_SOCKET` overrides the endpoint.
- **Why JSON, not P7's TOML.**
  - Setting values are arbitrary JSON, including `null` (a colour set to off), and TOML has no
    null.
  - The daemon writes this file; people don't. DESIGN's P7 is refined to say so: TOML stays for
    files people edit (preferences, M3's profiles), and JSON is for state the daemon writes.
  - This also keeps a TOML library out of the daemon.
- **Writing it.**
  - Writes are atomic: a temporary file in the same directory, then a rename.
  - Changes are batched into one write after 1 s without changes, and the file is written once
    more on Quit. A crash loses at most that last second.
- **Reading it.**
  - The file is read once at startup.
  - If it can't be parsed, it is renamed to `devices.json.bad-<unix time>`, the daemon logs one
    line and starts empty. It doesn't refuse to run.

### Model changes (`crates/model`)

- **`SettingSpec.persistence`**: `volatile`, `flash` or `host`. When it's missing it means
  `volatile`, and it isn't serialized when it's `volatile`, so the prototype fixture still
  round-trips unchanged. Drivers set it explicitly on every setting.
- **`SettingSpec.role`**: an optional string naming what the setting means, for M2's quick controls
  and M3's profiles. Not serialized when absent. The first vocabulary:
  - `dpi`, `polling_rate`, `onboard_profiles`;
  - `sidetone`, `equalizer`;
  - `sleep_timer`, `lighting`.

  Specs 2 and 3 may add more.
- **New types:** `DeviceInfo`, `DeviceKind`, `SupportLevel` and `Snapshot`.
- **`SettingSpec::validate`**: returns the normalized value, or the reason it's invalid.

### IPC protocol 1

- `PROTOCOL` becomes 1. The UI and `famulusctl` move to it in the same change. A client that asks
  for protocol 0 gets M0's -32001 error.
- **Requests:**

  | Method | Params | Result |
  |---|---|---|
  | `hello` | as in v0 | as in v0 |
  | `devices.list` | none | For each device, sorted by id: `DeviceInfo` (without the info pairs), `online`, `battery` |
  | `device.snapshot` | `device` | `DeviceInfo` with the info pairs, `online`, `battery`, the setting specs, and their values from the session's cache (write-only ones from the store, or null if never written) |
  | `setting.read` | `device`, `setting` | A fresh read from the device. For a write-only setting, its last-written value, without device traffic |
  | `setting.write` | `device`, `setting`, `value` | The accepted value, read back where the device can report it. An `action` takes `null` |
  | `device.probe` | `device` | The driver's report (JSON). For `demo`, its definitions |
  | `interfaces.list` | none | M0's interface list, plus for each interface its driver, `unclaimed`, or why it couldn't be opened (such as "permission denied") |
  | `events.subscribe` | none | Subscribes the caller to the events below |

- **Events:**

  | Event | Params |
  |---|---|
  | `device.added` | the same item as `devices.list` |
  | `device.removed` | `device` |
  | `device.online` | `device`, `online` |
  | `battery.changed` | `device`, `battery` |
  | `setting.changed` | `device`, `setting`, `value` |

- M0's `devices.list` (interfaces) becomes `interfaces.list`, and `device.added` and
  `device.removed` now describe devices.

### famulusctl

- **Commands:** `status` (as in M0), `list`, `show <dev>`, `get <dev> <setting>`,
  `set <dev> <setting> [value]`, `watch`, and `probe [<dev>]`.
- **`<dev>`** is an id, a unique id prefix, or a case-insensitive fragment of the device's name. If
  it matches more than one device, the command lists the candidates and exits 2.
- **`show`** prints the settings by group, each with:
  - its label and id;
  - its current value;
  - what it accepts (choices, a range and step, keys, at most how many presets);
  - notes such as "write-only: last written" or "locked by onboard_profiles".
- **`probe`**
  - without a device, prints `interfaces.list` and every device's probe report;
  - with a device, prints only that device's report.

  The output is JSON, for attaching to an issue.
- **Values on the command line:**

  | Kind | Form |
  |---|---|
  | toggle | `on`, `off`, `true`, `false`, `1` or `0` |
  | choice | the choice's value, or its label (case-insensitive) |
  | range | an integer |
  | multi_range, choice_map | `key=value,...`; keys left out keep their current value |
  | dpi_presets | `400,800,1600` |
  | color | `#rrggbb`, or `off` |
  | action | no value |
  | text | the text |

  `--json '<value>'` works for every kind. The CLI validates the value before sending it, and the
  daemon checks it again.
- **Exit codes:** 0 for success, 1 for a daemon or device error (with the error's message), 2 for
  a usage error.
  - A value the setting doesn't accept is a usage error: it is caught before anything is sent.
  - A device or setting that doesn't exist is a daemon error, as if the daemon had answered it.

### Demo mode

- **`famulusd --demo`** runs only the `demo` driver and doesn't touch HID: no enumeration, no
  hotplug.
- **The devices** are a port of `prototype/famulus/backends/demo.py`:
  - **a Logitech-like mouse:** `dpi_extended` (choice_map), report rate, and onboard profiles
    that lock the other two, all `host`; plus a `volatile` toggle;
  - **a headset:** sidetone (range), equalizer (multi_range) and auto-off, all `flash`;
  - **a SteelSeries-like mouse:** DPI presets, polling rate, colours and an action, all
    write-only and `flash`.

  Together they cover every setting kind except `text`, plus locks, write-only settings and all
  three persistences.
- **Threads.** Each demo device is a pseudo-interface (vendor 0) that the `demo` driver claims, so
  it takes the same path as a real interface: a worker thread of its own, but with no reader.
  `interfaces.list` shows the three pseudo-interfaces, claimed by `demo`.
- **State.** Without `FAMULUS_CONFIG_DIR`, demo state lives only in memory, so trying it leaves
  nothing behind. Every test that starts the daemon sets `FAMULUS_CONFIG_DIR` to a temporary
  directory.

### The M0 window

The window lists devices, with name, online state and battery, and follows the events. Device pages
are M2's work.

### Changes to M0 code

- **`apps/famulusd`**: the manager (`core.rs`) replaces M0's `Scanner` trait and the handles it held.
  - It keeps the hotplug debounce, the subscriber list and the tray count. The tray now counts
    devices, not interfaces.
  - The core's loop, the IPC server threads and the tray loop otherwise stay as they are.
- **`crates/ipc`**: protocol 1 types, the new error codes, and the client methods `famulusctl`
  needs.
- **`tools/budget`**: a `--demo` option that starts the daemon with `--demo`. CI's `budget` job
  measures `famulusd --demo` on Linux as well, which checks that idle workers make no wake-ups.

### Rejected alternatives

| Alternative | Why not |
|---|---|
| All device I/O on the core thread | One asleep device's timeouts would stall every client, and notifications would only be seen when polled (DESIGN section 6, rule 1). |
| An async runtime | Reopens M0's "threads, no async runtime" decision (section 5.4) and needs an async HID crate in place of hidapi, for no gain at this scale. |
| One shared handle with `unsafe impl Sync` | hidapi doesn't promise that one handle can be read and written from two threads; two handles are safe on every OS. |
| A worker per device | A receiver's devices share one interface, so the interface is the unit of I/O. |
| Polling for online state or battery | DESIGN section 6, rule 1. A driver asks for a timer only for devices that can't report it. |
| State in TOML | No null. |
| State in Solaar's or rivalcfg's files (as the prototype did) | P7: Famulus never writes to other programs' files. |
| JSON-only CLI values | Clumsy for maps and lists, which are common (EQ, DPI presets). |
| Fake devices only in tests | `--demo` also serves M2's UI work, anyone without the hardware, and the idle check in CI. |

## Scope boundaries

This spec doesn't:

- implement any real device protocol: SteelSeries is spec 2 and Logitech spec 3. Until spec 2,
  real devices appear only in `interfaces.list`;
- build device pages or controls in the UI (M2);
- add profiles, focus detection, or postponing traffic while a game runs (M3);
- import settings from Solaar or rivalcfg (P7's one-time import);
- generate udev rules or package anything (M2);
- show notifications, such as low battery (M2);
- handle device firmware, pairing or onboard profile editing (DESIGN, "Later").

## Acceptance criteria

**Drivers, threads and transports**

1. `crates/drivers` defines `Driver` and `Session`, and `crates/hid` defines `Transport` with
   `hidapi`, `fake` and `replay` implementations. Tests cover:
   - the fake transport's scripted exchanges, including an unexpected report failing;
   - replay delivering recorded input and rejecting an outgoing report that doesn't match;
   - a recording written by `--record`'s writer read back by `replay`.
2. Manager tests with a fake scanner and fake drivers show:
   - only claimed interfaces are opened;
   - the first claiming driver wins;
   - a removed interface's devices are reported gone.
3. On Linux CI, `famulus-budget` measures `famulusd --demo` idle with 0 wake-ups, and within the
   P4 budget.

**Device manager**

4. Tests with fake drivers show:
   - a device is online only when its session says so;
   - on coming online, stored `host` values are re-applied in the driver's setting order, values
     the device already reports and locked settings are skipped, and `device.online` comes after
     the re-apply;
   - battery is null while offline.
5. Tests show:
   - invalid values never reach the driver; one test per rule in `SettingSpec::validate`;
   - a locked write is refused with -32013 and the lock's details;
   - a value the device rejects isn't stored;
   - accepted values are stored according to their persistence and readability, and emit
     `setting.changed`.
6. A test shows a request to one device answered while another device's session is stalled, and
   the stalled request answered with -32016 when the timeout runs out. The test shortens the
   timeout.

**State store**

7. Tests cover:
   - an atomic write (the file is never half-written);
   - several changes within a second giving one write;
   - a final write on Quit;
   - an unparseable file renamed and the store starting empty;
   - the `FAMULUS_CONFIG_DIR` override;
   - `--demo` without it writing nothing.
8. Integration test: with `FAMULUS_CONFIG_DIR` set, a value written to a demo device survives a
   daemon restart. A write-only value shows as last written, and a `host` value is re-applied.

**IPC and CLI**

9. `crates/ipc` tests cover every protocol 1 request, event and error code (shape and round
   trip), and a protocol 0 client getting -32001.
10. `famulusctl` parses each kind's short form, `--json`, and the "keys left out keep their
    current value" merge, with unit tests. It rejects an invalid value before sending it.
11. Integration tests run `famulusctl` against `famulusd --demo` on a private endpoint and
    temporary config directory, on all three OSes in CI. They cover:
    - `list`, `show`, `get`;
    - `set` for every kind in the demo;
    - `set` on a locked setting, exiting 1 with the reason;
    - `watch` printing `setting.changed`;
    - `probe` printing valid JSON;
    - an ambiguous `<dev>` listing candidates and exiting 2.

**UI, design plan and hygiene**

12. The M0 window lists devices with online state and battery: view tests, and a screenshot of it
    against `famulusd --demo` on Linux.
13. `docs/DESIGN.md`:
    - M1 names this spec and the other two;
    - D3 is clarified (fixed per-device lighting settings are in M1);
    - P7 is refined (JSON for daemon-written state);
    - the Centurion risk is resolved (headset wave 1).
14. `scripts/verify.sh` passes and CI is green on all three OSes, including the `budget` and
    `deny` jobs. No test writes outside temporary directories.

## Open questions

- **Two identical devices** (the same SteelSeries model, twice) get `#2` ids. After replugging in
  a different order, their stored values may swap. This is acceptable until someone owns two of
  the same mouse.
- **Wired and wireless modes of one mouse** (the Aerox 9 is `1038:185a` wired, `1038:1858` over
  2.4 GHz) are separate devices, with separate stored values. Spec 2 may merge them.
- **The 10 s request timeout** may be wrong for some devices; HID++ receivers wake sleeping devices
  slowly. Spec 3 can change it.
- **The macOS location**: `Application Support` is Apple's place for app data; `Preferences` is for
  `NSUserDefaults` property lists, which this file isn't. Revisit if a sandboxed build ever
  happens.
