# Famulus prototype (Python/GTK)

A cross-brand configurator for gaming peripherals: DPI, polling rate, sidetone,
EQ, battery, lighting, sleep timers. Think OpenRGB, but for everything that isn't RGB.

This is a **proof of concept**. It doesn't reimplement any protocols. It wraps:

| Brand       | Library                                              | Devices                                   |
|-------------|------------------------------------------------------|-------------------------------------------|
| Logitech    | [Solaar](https://github.com/pwr-Solaar/Solaar)'s `logitech_receiver` | HID++ mice, keyboards, headsets (Unifying / Bolt / Lightspeed / USB / BT) |
| SteelSeries | [rivalcfg](https://github.com/flozz/rivalcfg)         | Rival / Sensei / Aerox / Prime / Kana / Kinzu mice |

## Running

Needs Python ≥ 3.10, GTK 4, libadwaita ≥ 1.6, PyGObject, hidapi, `solaar` and `rivalcfg`.
On Arch: `pacman -S python-gobject libadwaita python-hidapi solaar` plus `rivalcfg` from the AUR.
Install the udev rules that ship with Solaar and rivalcfg so your user can open `/dev/hidraw*`.

Run these from this directory (`prototype/`):

```sh
python -m famulus            # real hardware
python -m famulus --demo     # fake devices, no hardware needed
python -m famulus --debug    # verbose logs from UI + device service
python -m unittest tests.test_wire tests.test_logitech_recovery
```

## Architecture

```
┌──────────── UI process (GTK 4 / libadwaita) ────────────┐
│ ui/window.py   sidebar, device pages, polling, hotplug  │
│ ui/rows.py     one widget type per setting Kind         │
│ client.py      async JSON-RPC proxy (GLib main loop)    │
└────────────────────────┬────────────────────────────────┘
                         │ JSON lines over stdin/stdout
┌────────────────────────┴── device service process ──────┐
│ service.py     serial request loop; owns all HID I/O    │
│ wire.py        NamedInt / dict-key <-> JSON mapping     │
│ model.py       Device / SettingSpec / Battery (neutral) │
│ backends/      logitech.py (Solaar) · steelseries.py    │
│                (rivalcfg) · demo.py                     │
└─────────────────────────────────────────────────────────┘
```

Why two processes? Solaar's library imports GDK 3 when it loads, which can't
coexist with a GTK 4 UI. The split also keeps blocking HID I/O off the UI thread,
and it leaves room for a CLI, tray icon or DBus front end later, like OpenRGB's SDK server.

Each backend turns its devices into a list of `SettingSpec`s, using a small set
of kinds: `TOGGLE`, `CHOICE`, `RANGE`, `MULTI_RANGE` (EQ), `CHOICE_MAP` (DPI X/Y/LOD),
`DPI_PRESETS`, `COLOR`, `ACTION`, `TEXT`. The UI renders those generically and
knows nothing about the brand. Settings are grouped (Performance, Audio, Lighting,
Power, Buttons & Scrolling) by name heuristics in each backend.

Adding a brand means writing one `Backend` subclass with `discover()`, plus a `Device`
with `battery()`, `settings()`, `read()` and `write()`.

## Behaviour and limitations

- **SteelSeries mice are write-only.** rivalcfg can read battery level only. The UI shows the
  last values written, stored in `~/.config/rivalcfg/` (the same file the rivalcfg CLI uses) and labels them as such.
  Every change also sends the mouse's "save to onboard memory" command, so writes are debounced (250 ms).
- **Logitech changes are saved to Solaar's config** (`~/.config/solaar/config.yaml`) only after the device accepts them,
  so Solaar re-applies them too. If Solaar is running at the same time, both talk to the device. That works, but the last writer wins.
- **Logitech gaming mice with an active onboard profile** ignore host DPI and report-rate changes (HID++ errors 2 and 5).
  Those rows are shown disabled with an explanation until *Onboard Profiles* is set to *Disabled*. With profiles disabled,
  the mouse may forget host settings when it powers off unless Solaar is running to re-apply them. Famulus doesn't re-apply on reconnect yet.
- Some wireless dongles (e.g. the PRO X headset's) answer pings even with the headset off. A Logitech device only counts as
  online once a real feature request works. If one fails, Solaar's device object is rebuilt on the next poll, because Solaar
  caches feature tables and settings probed while the device was off.
- Solaar setting types not mapped yet: per-key toggles, gesture params, RGB zones, key remapping
  (`HETERO`, `MULTIPLE_TOGGLE`, `MAP_RANGE`…). They're listed under *Device → Only in Solaar*.
- Sleeping wireless devices show an "asleep" page. The app polls every 15 s and reloads the page
  when the device answers again. Hotplug is detected by checking the HID device list every 3 s.
- No HID++ notification listener yet, so battery and DPI-button changes show up on the next poll, not instantly.

## What's next

This prototype is the reference for the full app. That app is a Rust daemon with a Slint UI,
licensed GPL-3.0-or-later, adding per-game profiles and more brands on Linux, macOS and Windows.
The decisions, architecture and roadmap are in [docs/DESIGN.md](../docs/DESIGN.md).

## Licence

GPL-3.0-or-later, like the rest of the repository: see the [notice](../README.md#licence)
and [LICENSE](../LICENSE).
