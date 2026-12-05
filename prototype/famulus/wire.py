# SPDX-License-Identifier: GPL-3.0-or-later
"""JSON encoding of specs and values between the device service and the UI.

Backends use rich objects (Solaar's NamedInt choices and keys, tuples...). On
the wire everything becomes JSON primitives; the service maps them back to the
original objects with `restore_value` before calling the backend.
"""

from __future__ import annotations

from typing import Any

from .model import Battery, BatteryState, Choice, Group, Kind, SettingSpec


def prim(v: Any) -> Any:
    if v is None or isinstance(v, bool):
        return v
    if isinstance(v, int):
        return int(v)  # NamedInt -> int
    if isinstance(v, float):
        return v
    if isinstance(v, str):
        return str(v)
    if isinstance(v, (list, tuple)):
        return [prim(x) for x in v]
    return str(v)


# ---------------------------------------------------------------- specs


def spec_to_wire(s: SettingSpec) -> dict:
    return {
        "id": s.id,
        "label": s.label,
        "kind": s.kind.value,
        "group": s.group.name,
        "description": s.description,
        "choices": [[prim(c.value), c.label] for c in s.choices],
        "minimum": s.minimum,
        "maximum": s.maximum,
        "step": s.step,
        "unit": s.unit,
        "keys": [[prim(k), label] for k, label in s.keys],
        "key_choices": [[prim(k), [[prim(c.value), c.label] for c in cs]] for k, cs in s.key_choices.items()],
        "max_items": s.max_items,
        "allow_off": s.allow_off,
        "readable": s.readable,
        "locked_by": s.locked_by,
        "unlocked_values": [prim(v) for v in s.unlocked_values],
    }


def spec_from_wire(d: dict) -> SettingSpec:
    return SettingSpec(
        id=d["id"],
        label=d["label"],
        kind=Kind(d["kind"]),
        group=Group[d["group"]],
        description=d["description"],
        choices=[Choice(v, label) for v, label in d["choices"]],
        minimum=d["minimum"],
        maximum=d["maximum"],
        step=d["step"],
        unit=d["unit"],
        keys=[(k, label) for k, label in d["keys"]],
        key_choices={k: [Choice(v, label) for v, label in cs] for k, cs in d["key_choices"]},
        max_items=d["max_items"],
        allow_off=d["allow_off"],
        readable=d["readable"],
        locked_by=d.get("locked_by"),
        unlocked_values=list(d.get("unlocked_values") or []),
    )


# ---------------------------------------------------------------- values
# Dicts are sent as [[key, value], ...] because JSON object keys must be strings.


def value_to_wire(spec: SettingSpec, v: Any) -> Any:
    if isinstance(v, dict):
        return [[prim(k), prim(x)] for k, x in v.items()]
    return prim(v)


def value_from_wire(spec: SettingSpec, v: Any) -> Any:
    if spec.kind in (Kind.MULTI_RANGE, Kind.CHOICE_MAP) and isinstance(v, list):
        return {k: x for k, x in v}
    return v


def _match(options, wire_value):
    for o in options:
        if prim(o) == wire_value:
            return o
    return wire_value


def restore_value(spec: SettingSpec, wire_value: Any) -> Any:
    """Service side: map a value written by the UI back to backend objects."""
    k = spec.kind
    if k == Kind.CHOICE:
        return _match([c.value for c in spec.choices], wire_value)
    if k == Kind.MULTI_RANGE:
        keys = [key for key, _ in spec.keys]
        pairs = wire_value.items() if isinstance(wire_value, dict) else wire_value
        return {_match(keys, kk): int(x) for kk, x in pairs}
    if k == Kind.CHOICE_MAP:
        key_w, item_w = wire_value
        key = _match([key for key, _ in spec.keys], key_w)
        item = _match([c.value for c in spec.key_choices.get(key, [])], item_w)
        return (key, item)
    return wire_value


# ---------------------------------------------------------------- battery


def battery_to_wire(b: Battery | None) -> dict | None:
    if b is None:
        return None
    return {"level": b.level, "state": b.state.value, "voltage_mv": b.voltage_mv}


def battery_from_wire(d: dict | None) -> Battery | None:
    if d is None:
        return None
    return Battery(level=d["level"], state=BatteryState(d["state"]), voltage_mv=d.get("voltage_mv"))
