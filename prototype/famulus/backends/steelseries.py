# SPDX-License-Identifier: GPL-3.0-or-later
"""SteelSeries backend: mice via rivalcfg.

rivalcfg describes each mouse with a declarative profile (command bytes plus a
"value_type" handler). We read those profiles to build the UI, and use the
generated `Mouse.set_<name>()` methods to write.

SteelSeries mice are write-only for settings: the protocol rivalcfg uses can't
report the current DPI, colours and so on. Only battery can be read back. We
show the last value rivalcfg stored in ~/.config/rivalcfg/<vid>_<pid>.device.json,
which is the same file the rivalcfg CLI uses, so the two stay in sync.
"""

from __future__ import annotations

import logging
import re
from typing import Any

from ..model import Backend, Battery, BatteryState, Choice, Device, Group, Kind, SettingSpec

log = logging.getLogger(__name__)

try:
    from rivalcfg.version import VERSION as _RIVALCFG_VERSION
    from rivalcfg import devices as _rdevices
    from rivalcfg import mouse as _rmouse
    from rivalcfg.handlers.choice import choices_to_list as _choices_to_list
    from rivalcfg.color_helpers import parse_color_string as _parse_color

    _IMPORT_ERROR = None
except Exception as e:  # pragma: no cover
    _IMPORT_ERROR = e


def _group_for(name: str, info: dict) -> Group:
    vt = info.get("value_type")
    if name in ("sensitivity", "polling_rate") or "dpi" in name:
        return Group.PERFORMANCE
    if name in ("sleep_timer", "dim_timer") or "timer" in name:
        return Group.POWER
    if vt in ("rgbcolor", "reactive_rgbcolor", "rgbgradient", "rgbgradientv2") or re.search(
        r"(color|colour|light|effect|led)", name
    ):
        return Group.LIGHTING
    if vt == "buttons" or "button" in name:
        return Group.INPUT
    return Group.OTHER


def _unit_from_description(desc: str) -> str:
    m = re.search(r"\((minutes|seconds|ms|Hz|DPI)", desc or "", re.I)
    if not m:
        return ""
    return {"minutes": " min", "seconds": " s"}.get(m.group(1).lower(), " " + m.group(1))


def _to_hex(color) -> str | None:
    if color is None or (isinstance(color, str) and color.lower() in ("off", "disable", "none")):
        return None
    if isinstance(color, (list, tuple)) and len(color) == 3:
        r, g, b = color
    else:
        r, g, b = _parse_color(str(color))
    return f"#{r:02x}{g:02x}{b:02x}"


class SteelSeriesMouse(Device):
    brand = "SteelSeries"
    kind = "mouse"

    def __init__(self, vendor_id: int, product_id: int, model_name: str):
        self.vendor_id, self.product_id = vendor_id, product_id
        self.name = model_name
        self.uid = f"steelseries:{vendor_id:04x}:{product_id:04x}"
        self.connection = "2.4 GHz dongle" if "wireless mode" in model_name.lower() else "USB"
        self._mouse = None
        self._error: str | None = None
        self._open()
        profile = _rdevices.get_profile(vendor_id, product_id)
        self._profile = profile
        self._specs = {n: s for n, s in ((n, self._spec_for(n, i)) for n, i in profile["settings"].items()) if s}

    def _open(self):
        try:
            self._mouse = _rmouse.get_mouse(self.vendor_id, self.product_id)
            self._error = None
        except Exception as e:
            self._mouse = None
            self._error = str(e)
            log.warning("%s: %s", self.name, e)

    @property
    def online(self) -> bool:
        return self._mouse is not None

    def refresh(self) -> None:
        if self._mouse is None:
            self._open()

    def battery(self) -> Battery | None:
        if self._mouse is None or "battery_level" not in self._profile:
            return None
        try:
            b = self._mouse.battery
        except Exception as e:
            log.debug("%s battery: %r", self.name, e)
            return None
        if b.get("level") is None:
            return None  # mouse asleep / off while dongle is plugged in
        state = BatteryState.CHARGING if b.get("is_charging") else BatteryState.DISCHARGING
        if b.get("is_charging") and b["level"] >= 100:
            state = BatteryState.FULL
        return Battery(level=b["level"], state=state)

    # -- settings -----------------------------------------------------------

    def _spec_for(self, name: str, info: dict) -> SettingSpec | None:
        vt = info.get("value_type") or "none"
        desc = info.get("description", "")
        label = info.get("label") or name.replace("_", " ")
        label = label[:1].upper() + label[1:]
        common = dict(id=name, label=label, description=desc, group=_group_for(name, info), readable=False)

        if vt == "choice":
            raw = _choices_to_list(info["choices"])
            unit = " Hz" if name == "polling_rate" else ""
            choices = []
            for c in raw:
                value = int(c) if str(c).isdigit() else c
                choices.append(Choice(value, f"{c}{unit}"))
            return SettingSpec(kind=Kind.CHOICE, choices=choices, **common)

        if vt in ("range", "range_choice"):
            lo, hi, step = info["input_range"]
            unit = " DPI" if vt == "range_choice" else _unit_from_description(desc)
            return SettingSpec(kind=Kind.RANGE, minimum=lo, maximum=hi, step=step, unit=unit, **common)

        if vt in ("multidpi_range", "multidpi_range_choice", "multidpi_range_choice_xy"):
            lo, hi, step = info["input_range"]
            return SettingSpec(
                kind=Kind.DPI_PRESETS,
                minimum=lo,
                maximum=hi,
                step=step,
                max_items=info.get("max_preset_count", 1),
                unit=" DPI",
                **common,
            )

        if vt in ("rgbcolor", "reactive_rgbcolor"):
            return SettingSpec(kind=Kind.COLOR, allow_off=(vt == "reactive_rgbcolor"), **common)

        if vt == "none":
            return SettingSpec(kind=Kind.ACTION, **common)

        if vt in ("rgbgradient", "rgbgradientv2", "buttons"):
            return SettingSpec(kind=Kind.TEXT, **common)

        log.info("%s: unsupported rivalcfg value_type %s for %s", self.name, vt, name)
        return None

    def settings(self) -> list[SettingSpec]:
        return list(self._specs.values())

    def _stored(self, name: str):
        if self._mouse is not None:
            return self._mouse.mouse_settings.get(name)
        return self._profile["settings"][name].get("default")

    def read(self, setting_id: str) -> Any:
        spec = self._specs[setting_id]
        value = self._stored(setting_id)
        if spec.kind == Kind.DPI_PRESETS:
            if isinstance(value, str):
                return [int(v.split(":")[0]) for v in value.replace(" ", "").split(",") if v]
            if isinstance(value, (int, float)):
                return [int(value)]
            return [int(v[0] if isinstance(v, (list, tuple)) else v) for v in (value or [])]
        if spec.kind == Kind.COLOR:
            try:
                return _to_hex(value)
            except Exception:
                return None
        if spec.kind == Kind.TEXT and not isinstance(value, str):
            return "" if value is None else str(value)
        return value

    def write(self, setting_id: str, value: Any) -> Any:
        if self._mouse is None:
            raise IOError(self._error or f"{self.name} is not connected")
        spec = self._specs[setting_id]
        setter = getattr(self._mouse, f"set_{setting_id}")
        if spec.kind == Kind.ACTION:
            setter()
        elif spec.kind == Kind.DPI_PRESETS:
            setter(", ".join(str(int(v)) for v in value))
        elif spec.kind == Kind.COLOR:
            setter("off" if value is None else value)
        else:
            setter(value)
        # Persist to onboard memory (where supported) and to rivalcfg's settings file.
        if self._profile.get("save_command"):
            self._mouse.save()
        else:
            self._mouse.mouse_settings.save()
        return None if spec.kind == Kind.ACTION else self.read(setting_id)

    def info(self) -> dict[str, str]:
        out = {
            "Connection": self.connection,
            "USB ID": f"{self.vendor_id:04x}:{self.product_id:04x}",
            "Driver": f"rivalcfg {_RIVALCFG_VERSION}",
        }
        if self._error:
            out["Error"] = self._error
        return out

    def close(self) -> None:
        if self._mouse is not None:
            try:
                self._mouse.close()
            except Exception:
                pass
            self._mouse = None


class SteelSeriesBackend(Backend):
    name = "SteelSeries (rivalcfg)"

    def __init__(self):
        self._devices: list[SteelSeriesMouse] = []

    def available(self):
        if _IMPORT_ERROR is not None:
            return False, f"rivalcfg is not importable: {_IMPORT_ERROR}"
        return True, ""

    def discover(self) -> list[Device]:
        for d in self._devices:
            d.close()
        self._devices = [
            SteelSeriesMouse(p["vendor_id"], p["product_id"], p["name"].replace("\xa0", " "))
            for p in _rdevices.list_plugged_devices()
        ]
        return list(self._devices)
