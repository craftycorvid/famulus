#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Records what rivalcfg sends, as golden vectors for Famulus's SteelSeries engine.

Run by hand, with rivalcfg 4.17.0 installed, after tools/rivalcfg-import:

    python3 -I tools/golden/rivalcfg.py

For every connection of every definition in crates/devicedb/devices/steelseries,
it drives rivalcfg's own Mouse class over rivalcfg's FakeDevice, which keeps
what would be written, and writes crates/drivers/tests/golden/rivalcfg-4.17.0.json:
for each sample value (in Famulus form) the report type and bytes rivalcfg
sends, and the same for the save command and the battery and firmware
requests. Running it again writes the same bytes.
"""

import json
import os
import sys
import tomllib
from io import BytesIO
from pathlib import Path

os.environ["RIVALCFG_DEBUG_NO_COMMAND_DELAY"] = "1"

from rivalcfg import devices  # noqa: E402
from rivalcfg.mouse import Mouse  # noqa: E402
from rivalcfg.mouse_settings import FakeMouseSettings  # noqa: E402
from rivalcfg.usbhid import HID_REPORT_TYPE_FEATURE, HID_REPORT_TYPE_OUTPUT, FakeDevice  # noqa: E402
from rivalcfg.version import VERSION  # noqa: E402

EXPECTED_VERSION = "4.17.0"
ROOT = Path(__file__).resolve().parents[2]
DEFINITIONS = ROOT / "crates/devicedb/devices"
OUT = ROOT / f"crates/drivers/tests/golden/rivalcfg-{EXPECTED_VERSION}.json"

COLOURS = ["#12ab34", "#ffffff"]
STEADY = "#ff8000"
THREE_STOPS = {"duration": 1000, "stops": [[0, "#ff0000"], [33, "#00ff00"], [66, "#0000ff"]]}
TO_THE_END = {"duration": 500, "stops": [[0, "#ff0000"], [100, "#0000ff"]]}
PALETTE = ["#ff0000", "#ff8000", "#ffff00", "#00ff00", "#00ffff", "#0000ff", "#ff00ff"]


def on_steps(minimum, maximum, step, count):
    """`count` values spread from minimum to maximum, each on a step."""
    steps = (maximum - minimum) // step
    if count == 1:
        return [minimum]
    return [minimum + round(i * steps / (count - 1)) * step for i in range(count)]


def most_stops(count):
    stops = [[i * 7, PALETTE[i % len(PALETTE)]] for i in range(count)]
    return {"duration": 2000, "stops": stops}


def samples(setting):
    """Sample values for a setting, in Famulus form, as the spec lists them."""
    kind = setting["kind"]
    if kind == "choice":
        return [c["value"] for c in setting["choices"]]
    if kind == "range":
        low, high, step = setting["range"]
        return sorted(set(on_steps(low, high, step, 3)))
    if kind == "dpi_presets":
        low, high, step = setting["range"]
        most = setting["max_items"]
        values = [[low]]
        if most > 1:
            values.append(on_steps(low, high, step, most))
        return values
    if kind == "color":
        return COLOURS + ([None] if setting.get("allow_off") else [])
    if kind == "gradient":
        return [STEADY, THREE_STOPS, TO_THE_END, most_stops(setting["max_items"])]
    if kind == "choice_map":
        default = [list(pair) for pair in setting["default"]]
        values = [default]
        offered = {c["value"] for c in setting["choices"]}
        for i, target in enumerate(["pageup", "mute", "disabled", "dpi"], start=1):
            if target in offered and i < len(default):
                remapped = [list(pair) for pair in default]
                remapped[i][1] = target
                values.append(remapped)
        return values
    if kind == "action":
        return [None]
    raise ValueError(f"no samples for {kind}")


def rivalcfg_args(setting, value):
    """A Famulus value as the arguments of rivalcfg's set_<setting>()."""
    kind = setting["kind"]
    if kind == "action":
        return []
    if kind == "color" and value is None:
        return ["off"]
    if kind == "gradient" and isinstance(value, dict):
        colors = [{"pos": pos, "color": color} for pos, color in value["stops"]]
        return [{"duration": value["duration"], "colors": colors}]
    if kind == "choice_map":
        return [{"buttons": dict(value)}]
    return [value]


class Recorder:
    """A rivalcfg Mouse over a FakeDevice, one command at a time."""

    def __init__(self, usb):
        vendor, product = (int(part, 16) for part in usb.split(":"))
        profile = devices.get_profile(vendor, product)
        self.device = FakeDevice()
        settings = FakeMouseSettings(vendor, product, profile)
        self.mouse = Mouse(self.device, profile, settings)

    def record(self, action):
        self.device.bytes = BytesIO()
        action()
        written = self.device.bytes.getvalue()
        kind = {HID_REPORT_TYPE_OUTPUT: "output", HID_REPORT_TYPE_FEATURE: "feature"}[written[0]]
        return {"report": kind, "bytes": written[1:].hex()}


def vectors_for(name, definition):
    vectors = []
    for connection, info in definition["connection"].items():
        usb = next(
            ids[0] for model in definition["model"] for over, ids in model["usb"].items() if over == connection
        )
        recorder = Recorder(usb)
        mouse = recorder.mouse
        where = {"file": f"steelseries/{name}", "connection": connection}
        for setting in definition["setting"]:
            method = getattr(mouse, "set_" + setting["id"])
            for value in samples(setting):
                args = rivalcfg_args(setting, value)
                sent = recorder.record(lambda: method(*args))
                vectors.append({**where, "setting": setting["id"], "value": value, **sent})
        vectors.append({**where, "request": "save", **recorder.record(mouse.save)})
        if "battery" in info:
            vectors.append({**where, "request": "battery", **recorder.record(lambda: mouse.battery)})
        if "firmware" in info:
            vectors.append(
                {**where, "request": "firmware", **recorder.record(lambda: mouse.firmware_version_tuple)}
            )
    return vectors


def main():
    if VERSION != EXPECTED_VERSION:
        sys.exit(f"rivalcfg {VERSION} is installed; this tool records {EXPECTED_VERSION}")
    vectors = []
    for path in sorted((DEFINITIONS / "steelseries").glob("*.toml")):
        definition = tomllib.loads(path.read_text(encoding="utf-8"))
        vectors.extend(vectors_for(path.name, definition))
    lines = [json.dumps(v, ensure_ascii=False) for v in vectors]
    text = (
        "{\n"
        f'"rivalcfg": "{VERSION}",\n'
        '"generated_by": "tools/golden/rivalcfg.py",\n'
        '"vectors": [\n' + ",\n".join(lines) + "\n]\n}\n"
    )
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(text, encoding="utf-8")
    print(f"golden: {len(vectors)} vectors in {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
