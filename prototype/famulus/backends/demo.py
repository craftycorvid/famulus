# SPDX-License-Identifier: GPL-3.0-or-later
"""In-memory fake devices so the UI can be explored without hardware (`--demo`)."""

from __future__ import annotations

import time
from typing import Any

from ..model import Backend, Battery, BatteryState, Choice, Device, Group, Kind, SettingSpec


class _FakeDevice(Device):
    def __init__(self, uid, name, brand, kind, connection, specs, values, battery):
        self.uid, self.name, self.brand, self.kind, self.connection = uid, name, brand, kind, connection
        self._specs = {s.id: s for s in specs}
        self._values = values
        self._battery = battery

    @property
    def online(self):
        return True

    def battery(self):
        time.sleep(0.05)
        return self._battery

    def settings(self):
        return list(self._specs.values())

    def read(self, setting_id):
        time.sleep(0.01)
        return self._values.get(setting_id)

    def write(self, setting_id, value: Any):
        time.sleep(0.05)
        spec = self._specs[setting_id]
        if spec.kind == Kind.CHOICE_MAP:
            key, item = value
            self._values[setting_id] = {**self._values[setting_id], key: item}
        elif spec.kind != Kind.ACTION:
            self._values[setting_id] = value
        return self._values.get(setting_id)

    def info(self):
        return {"Connection": self.connection, "Driver": "demo"}


class DemoBackend(Backend):
    name = "Demo"

    def discover(self):
        rates = [Choice(v, f"{v} Hz") for v in (125, 250, 500, 1000, 2000, 4000, 8000)]
        dpi = [Choice(v, str(v)) for v in range(100, 32001, 50)]
        mouse = _FakeDevice(
            "demo:mouse", "PRO X SUPERLIGHT (demo)", "Logitech", "mouse", "Lightspeed receiver",
            [
                SettingSpec("dpi_extended", "Sensitivity (DPI)", Kind.CHOICE_MAP, Group.PERFORMANCE,
                            keys=[("X", "X"), ("Y", "Y")], key_choices={"X": dpi, "Y": dpi}),
                SettingSpec("report_rate", "Report rate", Kind.CHOICE, Group.PERFORMANCE, choices=rates),
                SettingSpec("onboard_profiles", "Onboard profiles", Kind.CHOICE, Group.PERFORMANCE,
                            choices=[Choice(0, "Disabled"), Choice(1, "Profile 1")]),
                SettingSpec("hires", "Scroll wheel high resolution", Kind.TOGGLE, Group.INPUT),
            ],
            {"dpi_extended": {"X": 800, "Y": 800}, "report_rate": 1000, "onboard_profiles": 0, "hires": True},
            Battery(73, BatteryState.DISCHARGING, 3900),
        )
        headset = _FakeDevice(
            "demo:headset", "Arctis Nova 7 (demo)", "SteelSeries", "headset", "2.4 GHz dongle",
            [
                SettingSpec("sidetone", "Sidetone", Kind.RANGE, Group.AUDIO, minimum=0, maximum=128, unit=""),
                SettingSpec("equalizer", "Equalizer", Kind.MULTI_RANGE, Group.AUDIO, minimum=-12, maximum=12,
                            unit=" dB", keys=[(i, lbl) for i, lbl in enumerate(
                                ["32", "64", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"])]),
                SettingSpec("auto_off", "Inactive time", Kind.RANGE, Group.POWER, minimum=0, maximum=90,
                            step=5, unit=" min"),
            ],
            {"sidetone": 40, "equalizer": {i: 0 for i in range(10)}, "auto_off": 30},
            Battery(100, BatteryState.CHARGING),
        )
        rival = _FakeDevice(
            "demo:rival", "Rival 3 Wireless (demo)", "SteelSeries", "mouse", "2.4 GHz dongle",
            [
                SettingSpec("sensitivity", "Sensitivity presets", Kind.DPI_PRESETS, Group.PERFORMANCE,
                            minimum=100, maximum=18000, step=100, max_items=5, unit=" DPI", readable=False),
                SettingSpec("polling_rate", "Polling rate", Kind.CHOICE, Group.PERFORMANCE, readable=False,
                            choices=[Choice(v, f"{v} Hz") for v in (125, 250, 500, 1000)]),
                SettingSpec("color", "Logo color", Kind.COLOR, Group.LIGHTING, readable=False),
                SettingSpec("reactive", "Reactive color", Kind.COLOR, Group.LIGHTING, allow_off=True,
                            readable=False),
                SettingSpec("rainbow", "Rainbow effect", Kind.ACTION, Group.LIGHTING, readable=False),
            ],
            {"sensitivity": [400, 800, 1600], "polling_rate": 1000, "color": "#ff5500", "reactive": None},
            Battery(15, BatteryState.DISCHARGING),
        )
        return [mouse, headset, rival]
