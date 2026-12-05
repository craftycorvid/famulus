# SPDX-License-Identifier: GPL-3.0-or-later
from __future__ import annotations

import logging

from ..model import Backend, Device

log = logging.getLogger(__name__)


def load_backends(demo: bool = False) -> list[Backend]:
    if demo:
        from .demo import DemoBackend

        return [DemoBackend()]
    from .logitech import LogitechBackend
    from .steelseries import SteelSeriesBackend

    return [LogitechBackend(), SteelSeriesBackend()]


def discover_all(backends: list[Backend]) -> tuple[list[Device], list[str]]:
    """Returns (devices, problems). Never raises."""
    devices: list[Device] = []
    problems: list[str] = []
    for b in backends:
        ok, why = b.available()
        if not ok:
            problems.append(f"{b.name}: {why}")
            continue
        try:
            devices.extend(b.discover())
        except PermissionError as e:
            problems.append(f"{b.name}: permission denied ({e}). Are the udev rules installed?")
        except Exception as e:
            log.exception("%s discovery failed", b.name)
            problems.append(f"{b.name}: {e}")
    return devices, problems
