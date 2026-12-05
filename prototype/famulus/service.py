# SPDX-License-Identifier: GPL-3.0-or-later
"""Device service: owns every backend and all HID I/O.

Runs in its own process (`python -m famulus.service`). That keeps hardware
access out of the UI, and it's also required: Solaar's library imports GDK 3,
which can't share a process with a GTK 4 UI.

Protocol: one JSON object per line.
  request:  {"id": 1, "method": "snapshot", "params": {"uid": "..."}}
  response: {"id": 1, "result": ...}   or   {"id": 1, "error": "message"}
Requests are handled strictly in order, so device commands never overlap.
"""

from __future__ import annotations

import argparse
import json
import logging
import os
import sys
from typing import Any

from . import wire
from .backends import discover_all, load_backends
from .model import Device, Kind

log = logging.getLogger("famulus.service")


def _hid_signature() -> list:
    import hid

    return sorted(
        [d["vendor_id"], d["product_id"], d["path"].decode(errors="replace")]
        for vid in (0x046D, 0x1038)
        for d in hid.enumerate(vid, 0)
    )


class Service:
    def __init__(self, demo: bool = False):
        self.demo = demo
        self.backends = load_backends(demo=demo)
        self.devices: dict[str, Device] = {}
        self._specs: dict[str, dict[str, Any]] = {}

    def _dev(self, uid: str) -> Device:
        try:
            return self.devices[uid]
        except KeyError:
            raise LookupError(f"unknown device {uid} (rescan?)") from None

    def _spec(self, uid: str, sid: str):
        specs = self._specs.get(uid)
        if not specs or sid not in specs:
            specs = self._specs[uid] = {s.id: s for s in self._dev(uid).settings()}
        return specs[sid]

    @staticmethod
    def _summary(d: Device, battery: bool = True) -> dict:
        return {
            "uid": d.uid,
            "name": d.name,
            "brand": d.brand,
            "kind": d.kind,
            "connection": d.connection,
            "online": d.online,
            "battery": wire.battery_to_wire(d.battery() if (battery and d.online) else None),
        }

    # ---- methods

    def discover(self) -> dict:
        for d in self.devices.values():
            try:
                d.close()
            except Exception:
                pass
        devices, problems = discover_all(self.backends)
        self.devices = {d.uid: d for d in devices}
        self._specs.clear()
        return {
            "devices": [self._summary(d) for d in devices],
            "problems": problems,
            "signature": None if self.demo else _hid_signature(),
        }

    def hid_signature(self) -> list | None:
        return None if self.demo else _hid_signature()

    def snapshot(self, uid: str) -> dict:
        d = self._dev(uid)
        d.refresh()
        out: dict[str, Any] = {"online": d.online, "battery": None, "specs": [], "values": {}, "errors": {}}
        if d.online:
            out["battery"] = wire.battery_to_wire(d.battery())
            specs = d.settings()
            self._specs[uid] = {s.id: s for s in specs}
            out["specs"] = [wire.spec_to_wire(s) for s in specs]
            for s in specs:
                try:
                    out["values"][s.id] = wire.value_to_wire(s, d.read(s.id))
                except Exception as e:
                    log.debug("read %s failed", s.id, exc_info=True)
                    out["errors"][s.id] = str(e) or e.__class__.__name__
        out["info"] = d.info()
        return out

    def read(self, uid: str, sid: str):
        spec = self._spec(uid, sid)
        return wire.value_to_wire(spec, self._dev(uid).read(sid))

    def write(self, uid: str, sid: str, value):
        spec = self._spec(uid, sid)
        result = self._dev(uid).write(sid, wire.restore_value(spec, value))
        return None if spec.kind == Kind.ACTION else wire.value_to_wire(spec, result)

    def poll(self) -> dict:
        out = {}
        for uid, d in self.devices.items():
            was = d.online
            try:
                d.refresh()
                out[uid] = {
                    "was_online": was,
                    "online": d.online,
                    "battery": wire.battery_to_wire(d.battery() if d.online else None),
                }
            except Exception as e:
                log.debug("poll %s: %r", uid, e)
        return out


def serve(demo: bool) -> int:
    # Keep the real stdout for the protocol; anything else that prints goes to stderr.
    proto_out = os.fdopen(os.dup(sys.stdout.fileno()), "w", buffering=1)
    sys.stdout = sys.stderr

    svc = Service(demo=demo)
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
        except json.JSONDecodeError:
            continue
        rid, method, params = req.get("id"), req.get("method"), req.get("params") or {}
        fn = getattr(svc, method, None) if method and not method.startswith("_") else None
        try:
            if fn is None:
                raise AttributeError(f"unknown method {method!r}")
            resp = {"id": rid, "result": fn(**params)}
        except Exception as e:
            log.debug("%s failed", method, exc_info=True)
            resp = {"id": rid, "error": str(e) or e.__class__.__name__}
        proto_out.write(json.dumps(resp) + "\n")
    return 0


def main(argv=None) -> int:
    p = argparse.ArgumentParser(prog="famulus.service")
    p.add_argument("--demo", action="store_true")
    p.add_argument("-d", "--debug", action="store_true")
    args = p.parse_args(argv)
    logging.basicConfig(
        level=logging.DEBUG if args.debug else logging.INFO,
        format="[service] %(levelname)s %(name)s: %(message)s",
        stream=sys.stderr,
    )
    if not args.debug:
        for noisy in ("logitech_receiver", "solaar", "hidapi"):
            logging.getLogger(noisy).setLevel(logging.CRITICAL)
    return serve(args.demo)


if __name__ == "__main__":
    sys.exit(main())
