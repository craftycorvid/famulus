# SPDX-License-Identifier: GPL-3.0-or-later
"""Export the prototype's demo devices as wire JSON.

The output is reference data for famulus-model's tests: the Rust types must
read and re-write it unchanged. The prototype itself is not modified.

Run from anywhere:  python3 tools/fixtures/export_prototype.py
"""

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "prototype"))

from famulus.backends.demo import DemoBackend  # noqa: E402
from famulus.model import Kind  # noqa: E402
from famulus.wire import battery_to_wire, spec_to_wire, value_to_wire  # noqa: E402

OUT = ROOT / "crates" / "model" / "tests" / "fixtures" / "prototype_demo.json"


def main() -> None:
    devices = []
    for d in DemoBackend().discover():
        specs = d.settings()
        devices.append(
            {
                "uid": d.uid,
                "name": d.name,
                "brand": d.brand,
                "kind": d.kind,
                "battery": battery_to_wire(d.battery()),
                "settings": [spec_to_wire(s) for s in specs],
                "values": {s.id: value_to_wire(s, d.read(s.id)) for s in specs if s.kind != Kind.ACTION},
            }
        )
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps({"devices": devices}, indent=2, ensure_ascii=False) + "\n")
    print(f"wrote {OUT.relative_to(ROOT)}: {len(devices)} devices, {sum(len(d['settings']) for d in devices)} settings")


if __name__ == "__main__":
    main()
