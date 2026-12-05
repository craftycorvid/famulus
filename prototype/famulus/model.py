# SPDX-License-Identifier: GPL-3.0-or-later
"""Vendor-neutral device model.

Every backend (Logitech via Solaar, SteelSeries via rivalcfg, ...) translates
its devices into these types so the UI never needs to know which library is
underneath.
"""

from __future__ import annotations

import enum
from abc import ABC, abstractmethod
from dataclasses import dataclass, field
from typing import Any


class Kind(enum.Enum):
    TOGGLE = "toggle"  # bool
    CHOICE = "choice"  # one of `choices`
    RANGE = "range"  # int in [minimum, maximum] by `step`
    MULTI_RANGE = "multi_range"  # {key: int} e.g. EQ bands; all share min/max
    CHOICE_MAP = "choice_map"  # {key: choice} e.g. DPI X / Y / LOD
    DPI_PRESETS = "dpi_presets"  # list[int] of 1..max_items DPI stages
    COLOR = "color"  # "#rrggbb" (or None == off when allow_off)
    ACTION = "action"  # fire-and-forget button, no value
    TEXT = "text"  # free-form string (escape hatch for exotic settings)


class Group(enum.Enum):
    """Sections shown in the UI, in display order."""

    PERFORMANCE = "Performance"
    AUDIO = "Audio"
    LIGHTING = "Lighting"
    POWER = "Power"
    INPUT = "Buttons & Scrolling"
    OTHER = "Other"


@dataclass
class Choice:
    value: Any  # opaque backend value passed back to write()
    label: str


@dataclass
class SettingSpec:
    id: str
    label: str
    kind: Kind
    group: Group = Group.OTHER
    description: str = ""
    # CHOICE
    choices: list[Choice] = field(default_factory=list)
    # RANGE / MULTI_RANGE / DPI_PRESETS
    minimum: int = 0
    maximum: int = 100
    step: int = 1
    unit: str = ""
    # MULTI_RANGE / CHOICE_MAP: ordered (key, label)
    keys: list[tuple[Any, str]] = field(default_factory=list)
    # CHOICE_MAP: per-key choices
    key_choices: dict[Any, list[Choice]] = field(default_factory=dict)
    # DPI_PRESETS
    max_items: int = 1
    # COLOR
    allow_off: bool = False
    # False when the hardware cannot report the value back and we are showing
    # the last value we (or the vendor tool) wrote.
    readable: bool = True
    # Another setting that overrides this one, e.g. Logitech "onboard_profiles":
    # while it holds a value outside `unlocked_values`, this setting can't be changed.
    locked_by: str | None = None
    unlocked_values: list[Any] = field(default_factory=list)


class BatteryState(enum.Enum):
    UNKNOWN = "unknown"
    DISCHARGING = "discharging"
    CHARGING = "charging"
    FULL = "full"


@dataclass
class Battery:
    level: int | None  # percent
    state: BatteryState = BatteryState.UNKNOWN
    voltage_mv: int | None = None


class Device(ABC):
    """A single configurable peripheral."""

    #: Stable id used to keep UI selection across rescans.
    uid: str
    name: str
    brand: str
    #: mouse / keyboard / headset / ...
    kind: str
    #: e.g. "USB", "Lightspeed receiver", "2.4 GHz dongle"
    connection: str = ""

    @property
    @abstractmethod
    def online(self) -> bool: ...

    def refresh(self) -> None:
        """Re-check connectivity. Called from the worker thread."""

    @abstractmethod
    def battery(self) -> Battery | None: ...

    @abstractmethod
    def settings(self) -> list[SettingSpec]: ...

    @abstractmethod
    def read(self, setting_id: str) -> Any: ...

    @abstractmethod
    def write(self, setting_id: str, value: Any) -> Any:
        """Apply value; return the value now in effect."""

    def info(self) -> dict[str, str]:
        return {}

    def close(self) -> None:
        pass


class Backend(ABC):
    name: str

    @abstractmethod
    def discover(self) -> list[Device]:
        """Enumerate supported devices. Called from the worker thread."""

    def available(self) -> tuple[bool, str]:
        return True, ""
