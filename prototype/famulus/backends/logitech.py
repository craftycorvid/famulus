# SPDX-License-Identifier: GPL-3.0-or-later
"""Logitech backend: HID++ 1.0 / 2.0 via Solaar's `logitech_receiver` package.

Solaar already knows how to talk to receivers (Unifying, Bolt, Lightspeed),
wired/Bluetooth devices and headsets, and it exposes every HID++ feature as a
typed `Setting` object. We map those onto famulus' generic SettingSpec.
"""

from __future__ import annotations

import logging
import re
from typing import Any

from ..model import Backend, Battery, BatteryState, Choice, Device, Group, Kind, SettingSpec

log = logging.getLogger(__name__)

try:
    from logitech_receiver import base as _base
    from logitech_receiver import device as _device
    from logitech_receiver import exceptions as _lexc
    from logitech_receiver import receiver as _receiver
    from logitech_receiver.settings import Kind as _LKind

    _IMPORT_ERROR = None
except Exception as e:  # pragma: no cover - depends on system packages
    _IMPORT_ERROR = e


# ---------------------------------------------------------------------------
# Setting classification

_GROUP_RULES: list[tuple[str, Group]] = [
    (r"^(dpi|dpi_extended|dpi-old|report_rate|report_rate_extended|pointer_speed|speed-change|onboard_profiles)$", Group.PERFORMANCE),
    (r"^(adc_power_management|headset-auto-sleep|headset-eco-mode|rgb_idle_timeout|rgb_sleep_timeout)$", Group.POWER),
    (r"(backlight|led|rgb|brightness|lighting|signature|onboard-effect)", Group.LIGHTING),
    (r"^(sidetone|equalizer|headset-)", Group.AUDIO),
    (r"(scroll|smart-shift|thumb|crown|keys|gkeys|gesture|fn-swap|hand-detection|force-sensing|haptic|analog)", Group.INPUT),
]


def _group_for(name: str) -> Group:
    for pattern, group in _GROUP_RULES:
        if re.search(pattern, name):
            return group
    return Group.OTHER


_RATE_RE = re.compile(r"^\s*(\d+(?:\.\d+)?)\s*(ms|us|µs)\s*$")


def _rate_label(label: str) -> str:
    """Solaar labels report rates as intervals ('1ms', '125us'); show Hz."""
    m = _RATE_RE.match(label)
    if not m:
        return label
    period_us = float(m.group(1)) * (1000 if m.group(2) == "ms" else 1)
    return f"{round(1_000_000 / period_us)} Hz"


def _choice_label(setting_name: str, value: Any) -> str:
    label = str(value)
    if setting_name.startswith("report_rate"):
        return _rate_label(label)
    return label


# ---------------------------------------------------------------------------


# Settings that an active onboard profile overrides (Solaar notes this in their descriptions).
_ONBOARD_CONTROLLED = {"dpi", "dpi_extended", "dpi-old", "report_rate", "report_rate_extended", "speed-change"}

_HIDPP20_ERRORS = {
    1: "unknown error",
    2: "invalid argument",
    3: "value out of range",
    4: "hardware error",
    5: "rejected by the device",
    6: "feature not available",
    7: "function not available",
    8: "device busy",
    9: "not supported",
}


def _explain(e: Exception) -> str:
    if isinstance(e, _lexc.FeatureCallError):
        code = getattr(e, "error", None)
        return f"device returned HID++ error {code} ({_HIDPP20_ERRORS.get(code, 'unknown')})"
    if isinstance(e, _lexc.NoSuchDevice):
        return "device is not responding (asleep or switched off?)"
    return str(e) or e.__class__.__name__


class LogitechDevice(Device):
    brand = "Logitech"

    def __init__(self, dev, via: str | None = None, factory=None):
        """`factory()` returns a brand-new Solaar device object for the same
        hardware. Solaar caches the feature table and settings list on first use,
        so a probe that ran while the device was off leaves the object
        unusable. Recreating it is the reliable way to recover."""
        self._dev = dev
        self._factory = factory
        self._healthy = False
        self._probed = False
        self.name = dev.name or dev.codename or "Logitech device"
        self.kind = str(dev.kind) if dev.kind is not None else "device"
        serial = getattr(dev, "serial", None) or getattr(dev, "unitId", None) or ""
        self.uid = f"logitech:{dev.wpid or getattr(dev, 'product_id', '')}:{serial}:{dev.number}"
        self.connection = via or "USB / Bluetooth"
        self._online = False
        self._specs: dict[str, SettingSpec] = {}
        self._settings: dict[str, Any] = {}
        self._unsupported: list[str] = []
        self.refresh()

    # -- connectivity -------------------------------------------------------

    @property
    def online(self) -> bool:
        return self._online

    def refresh(self) -> None:
        """A device is online only if it answers a ping *and* real feature
        requests. A headset dongle answers pings even with the headset off."""
        try:
            responding = bool(self._dev.ping())
        except Exception as e:
            log.debug("%s: ping failed: %r", self.name, e)
            responding = False
        if not responding:
            self._online = self._healthy = False
            return
        if self._healthy:
            self._online = True
            return
        # Responding but never successfully probed (or failed last time): start from scratch.
        if self._probed:
            self._recreate()
        self._probed = True
        self._online = True  # let the probe talk to it
        self._build_settings()
        self._healthy = self._probe()
        self._online = self._healthy
        if not self._healthy:
            log.info("%s answers pings but not feature requests; treating as offline", self.name)

    def _recreate(self) -> None:
        if self._factory is None:
            self._dev._settings = None
            self._dev._feature_settings_checked = False
            return
        old = self._dev
        try:
            new = self._factory()
        except Exception as e:
            log.debug("%s: recreate failed: %r", self.name, e)
            new = None
        if new is not None:
            self._dev = new
            if new is not old:
                try:
                    old.close()
                except Exception:
                    pass

    def _probe(self) -> bool:
        if self._battery_raw() is not None:
            return True
        for sid, s in self._settings.items():
            try:
                if s.read(cached=False) is not None:
                    return True
            except Exception:
                pass
        return False

    # -- battery ------------------------------------------------------------

    def battery(self) -> Battery | None:
        if not self._online:
            return None
        b = self._battery_raw()
        if b is None or b.level is None:
            return None
        status = str(getattr(b.status, "name", b.status) or "").upper()
        if "FULL" in status and "ALMOST" not in status:
            state = BatteryState.FULL
        elif "DISCHARG" in status:
            state = BatteryState.DISCHARGING
        elif "CHARG" in status:
            state = BatteryState.CHARGING
        else:
            state = BatteryState.UNKNOWN
        return Battery(level=int(b.level), state=state, voltage_mv=getattr(b, "voltage", None))

    def _battery_raw(self):
        try:
            return self._dev.battery()
        except Exception as e:
            log.debug("%s: battery failed: %r", self.name, e)
            return None

    # -- settings -----------------------------------------------------------

    def _build_settings(self) -> None:
        self._specs.clear()
        self._settings.clear()
        self._unsupported.clear()
        try:
            settings = list(self._dev.settings or [])
        except Exception as e:
            log.warning("%s: could not enumerate settings: %r", self.name, e)
            settings = []
        for s in settings:
            try:
                spec = self._spec_for(s)
            except Exception as e:
                log.warning("%s: skipping setting %s: %r", self.name, s.name, e)
                spec = None
            if spec is None:
                self._unsupported.append(s.label or s.name)
                continue
            self._specs[spec.id] = spec
            self._settings[spec.id] = s
        onboard = self._specs.get("onboard_profiles")
        if onboard is not None:
            onboard.description = (
                "An onboard profile stored on the device controls sensitivity, report rate and buttons. "
                "Disable it to set them from here; the device may then forget them after it powers off "
                "unless Solaar is running to re-apply them."
            )
            disabled = [c.value for c in onboard.choices if int(c.value) == 0]
            for sid in _ONBOARD_CONTROLLED & self._specs.keys():
                self._specs[sid].locked_by = "onboard_profiles"
                self._specs[sid].unlocked_values = disabled

    def _spec_for(self, s) -> SettingSpec | None:
        name = s.name
        group = _group_for(name)
        desc = (s.description or "").split("\n")[0]
        common = dict(id=name, label=s.label or name, group=group, description=desc)
        k = s.kind

        if k == _LKind.TOGGLE:
            return SettingSpec(kind=Kind.TOGGLE, **common)

        if k == _LKind.CHOICE:
            choices = [Choice(c, _choice_label(name, c)) for c in (s.choices or [])]
            return SettingSpec(kind=Kind.CHOICE, choices=choices, **common)

        if k == _LKind.RANGE:
            lo, hi = s.range
            unit = "%" if name == "sidetone" else ""
            if re.search(r"\bminutes?\b", desc, re.I):
                unit = " min"
            elif re.search(r"\bseconds?\b", desc, re.I):
                unit = " s"
            return SettingSpec(kind=Kind.RANGE, minimum=lo, maximum=hi, unit=unit, **common)

        if k in (_LKind.PACKED_RANGE, getattr(_LKind, "GRAPHIC_EQ", None)):
            v = s._validator
            keys = [(key, _eq_label(key)) for key in v.keys]
            unit = " dB" if "eq" in name else ""
            return SettingSpec(
                kind=Kind.MULTI_RANGE, minimum=v.min_value, maximum=v.max_value, keys=keys, unit=unit, **common
            )

        if k == _LKind.MAP_CHOICE:
            cmap = s._validator.choices  # {key: NamedInts}
            keys = [(key, str(key)) for key in cmap]
            key_choices = {key: [Choice(c, _choice_label(name, c)) for c in cmap[key]] for key in cmap}
            return SettingSpec(kind=Kind.CHOICE_MAP, keys=keys, key_choices=key_choices, **common)

        return None  # HETERO, MULTIPLE_TOGGLE, MAP_RANGE, COLOR... left to Solaar for now

    def settings(self) -> list[SettingSpec]:
        if self._online and not self._specs:
            self._build_settings()
        return list(self._specs.values())

    def read(self, setting_id: str) -> Any:
        s = self._settings[setting_id]
        try:
            value = s.read(cached=False)
        except Exception as e:
            raise IOError(_explain(e)) from e
        spec = self._specs[setting_id]
        if spec.kind == Kind.CHOICE_MAP and isinstance(value, dict):
            return dict(value)
        return value

    def write(self, setting_id: str, value: Any) -> Any:
        s = self._settings[setting_id]
        spec = self._specs[setting_id]
        # save=False: Solaar would otherwise record the value in its config *before*
        # sending it, keeping it even if the device rejects it. Persist only on success.
        try:
            if spec.kind == Kind.CHOICE_MAP:
                key, item = value
                result = s.write_key_value(key, item, save=False)
            else:
                result = s.write(value, save=False)
        except Exception as e:
            raise IOError(_explain(e)) from e
        if result is None:
            raise IOError("device did not acknowledge the change")
        current = self.read(setting_id)
        try:
            s.update(s._value if spec.kind == Kind.CHOICE_MAP else current, save=True)
        except Exception as e:
            log.debug("%s: could not persist %s: %r", self.name, setting_id, e)
        return current

    def info(self) -> dict[str, str]:
        d = self._dev
        out = {"Connection": self.connection}
        for label, attr in (("Codename", "codename"), ("Serial", "serial"), ("Product ID", "wpid")):
            val = getattr(d, attr, None)
            if val:
                out[label] = str(val)
        if self._online:
            try:
                out["Protocol"] = f"HID++ {d.protocol}"
                fw = [str(f.version) for f in (d.firmware or []) if getattr(f, "version", None)]
                if fw:
                    out["Firmware"] = ", ".join(fw)
            except Exception:
                pass
        if self._unsupported:
            out["Only in Solaar"] = ", ".join(self._unsupported)
        return out

    def close(self) -> None:
        # Receiver children are closed with their receiver; direct devices own their handle.
        if self._dev.receiver is None:
            try:
                self._dev.close()
            except Exception:
                pass


def _eq_label(key) -> str:
    s = str(key)
    m = re.match(r"^\s*(\d+)\s*Hz\s*$", s, re.I)
    if not m:
        return s
    hz = int(m.group(1))
    return f"{hz / 1000:g}k" if hz >= 1000 else str(hz)


class LogitechBackend(Backend):
    name = "Logitech (Solaar)"

    def __init__(self):
        self._handles: list[Any] = []  # keep receivers/devices (and their fds) alive

    def available(self):
        if _IMPORT_ERROR is not None:
            return False, f"Solaar's logitech_receiver package is not importable: {_IMPORT_ERROR}"
        return True, ""

    def _open_direct(self, info):
        return _device.create_device(_base, info)

    @staticmethod
    def _open_child(receiver, number):
        receiver._devices.pop(number, None)  # forget Solaar's cached object
        return receiver[number]

    def discover(self) -> list[Device]:
        for h in self._handles:
            try:
                h.close()
            except Exception:
                pass
        self._handles.clear()
        found: list[Device] = []
        for info in _base.receivers_and_devices():
            try:
                if info.isDevice:
                    d = _device.create_device(_base, info)
                    if d is None:
                        continue
                    found.append(LogitechDevice(d, factory=lambda info=info: self._open_direct(info)))
                else:
                    r = _receiver.create_receiver(_base, info)
                    if r is None:
                        continue
                    self._handles.append(r)
                    for d in r:
                        found.append(
                            LogitechDevice(d, via=r.name, factory=lambda r=r, n=d.number: self._open_child(r, n))
                        )
            except Exception as e:
                log.warning("Logitech: failed to open %s: %r", info.path, e)
        return found
