#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Records what Solaar sends and makes of the answers, as golden vectors for
Famulus's Logitech driver.

Run by hand, with Solaar 1.1.20 installed:

    python3 -I tools/golden/solaar.py

It runs Solaar's own code (Device, FeaturesArray, the hidpp20 readers,
settings_templates, the receivers and notifications) against fake devices
that answer from scripted replies, through Solaar's LowLevelInterface. Every
request is recorded as a HID++ message without its device index or software
ID: a feature by its ID (or a register), the function, the parameters and the
reply. With what Solaar makes of the replies, in Famulus form, they go to
crates/drivers/tests/golden/solaar-1.1.20.json. Running it again writes the
same bytes.

Solaar is Copyright (C) 2012-2013 Daniel Pavel and contributors, under the GNU
GPL, version 2 or later. This script is Famulus's own: it calls Solaar, and
copies none of it.
"""

import os

# Solaar translates its names when imported: read them untranslated.
os.environ["LANGUAGE"] = "C"
os.environ["LC_ALL"] = "C"

import importlib.metadata  # noqa: E402
import json  # noqa: E402
import struct  # noqa: E402
import sys  # noqa: E402
from pathlib import Path  # noqa: E402

from logitech_receiver import device as solaar_device  # noqa: E402
from logitech_receiver import exceptions, hidpp10_constants, hidpp20  # noqa: E402

EXPECTED_VERSION = "1.1.20"
VERSION = importlib.metadata.version("solaar")
ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / f"crates/drivers/tests/golden/solaar-{EXPECTED_VERSION}.json"

ROOT_FEATURE = 0x0000
FEATURE_SET = 0x0001
#: The data of a long reply, after its header: what Solaar's request returns.
REPLY_LEN = 16


class Script(Exception):
    """A request the fake device has no scripted reply for."""


def hexs(data):
    return bytes(data).hex()


def padded(data):
    data = bytes(data)
    if len(data) > REPLY_LEN:
        raise Script(f"a reply of {len(data)} bytes: {data.hex()}")
    return data + bytes(REPLY_LEN - len(data))


class FakeDevice:
    """A HID++ 2.0 device: a feature table, and replies by feature and function.

    `features` lists (feature ID, flags, version) from index 1; the root
    feature is index 0. A reply is bytes, a function of the parameters giving
    bytes, or an int: a HID++ 2.0 error code.
    """

    def __init__(self, protocol=(4, 5), features=(), replies=None):
        self.protocol = protocol
        self.table = [(ROOT_FEATURE, 0, 0)] + list(features)
        self.replies = dict(replies or {})
        self.log = []

    def index(self, feature):
        for i, (fid, _flags, _version) in enumerate(self.table):
            if fid == feature:
                return i
        return None

    def feature_call(self, index, function, params):
        if index >= len(self.table):
            raise Script(f"feature index {index} is past the table")
        feature, _flags, _version = self.table[index]
        if feature == ROOT_FEATURE and function == 0:
            wanted = struct.unpack("!H", params[:2])[0]
            at = self.index(wanted)
            reply = bytes([at, self.table[at][1], self.table[at][2]]) if at else bytes(3)
        elif feature == FEATURE_SET and function == 0:
            reply = bytes([len(self.table) - 1])
        elif feature == FEATURE_SET and function == 1:
            fid, flags, version = self.table[params[0]]
            reply = struct.pack("!HBB", fid, flags, version)
        else:
            reply = self.replies.get((feature, function))
            if reply is None:
                raise Script(f"no reply for feature {feature:04x} function {function} ({params.hex()})")
            if callable(reply):
                reply = reply(params)
        entry = {"feature": f"{feature:04x}", "function": function, "params": hexs(params)}
        if isinstance(reply, int):
            entry["error"] = reply
            self.log.append(entry)
            raise exceptions.FeatureCallError(number=1, request=(index << 8) | (function << 4), error=reply, params=params)
        entry["reply"] = hexs(padded(reply))
        self.log.append(entry)
        return padded(reply)


class FakeLowLevel:
    """Solaar's LowLevelInterface, answered by fake devices by number."""

    def __init__(self, devices):
        self.devices = devices

    def ping(self, handle, number, long_message=False):
        major, minor = self.devices[number].protocol
        return major + minor / 10.0

    def request(self, handle, devnumber, request_id, *params, no_reply=False, return_error=False, long_message=False, protocol=1.0):
        data = b"".join(struct.pack("B", p) if isinstance(p, int) else bytes(p) for p in params)
        if request_id >= 0x8000:
            raise Script(f"register request {request_id:04x}")
        return self.devices[devnumber].feature_call(request_id >> 8, (request_id >> 4) & 0x0F, data)

    def find_paired_node(self, receiver_path, index, timeout):
        return None

    def find_paired_node_wpid(self, receiver_path, index):
        return None

    def open_path(self, path):
        return None

    def close(self, handle):
        pass


class FakeReceiver:
    """Just enough of a receiver for Solaar's Device to sit behind."""

    handle = 1
    path = None
    isDevice = False

    def device_codename(self, number):
        return None

    def __bool__(self):
        return True

    def __contains__(self, number):
        return number == 1


def paired(fake, wpid="40B8", kind=hidpp10_constants.DEVICE_KIND.mouse):
    """A Solaar Device behind a fake receiver, in slot 1."""
    low = FakeLowLevel({1: fake})
    pairing = {"wpid": wpid, "kind": kind, "serial": None, "polling": None, "power_switch": None}
    return solaar_device.Device(low, FakeReceiver(), 1, True, pairing_info=pairing)


# Discovery


def name_replies(name):
    """Feature 0x0005's replies for `name`: its length, then 16-byte fragments."""
    encoded = name.encode("utf-8")
    return {
        (0x0005, 0): bytes([len(encoded)]),
        (0x0005, 1): lambda params: encoded[params[0] : params[0] + REPLY_LEN],
    }


def firmware_replies(entries):
    """Feature 0x0003's replies: the count, then each entry by index."""
    return {
        (0x0003, 0): bytes([len(entries)]),
        (0x0003, 1): lambda params: entries[params[0]],
    }


def firmware_entry(level, name, major, minor, build, extras=b""):
    return bytes([level]) + name.encode("ascii") + bytes([major, minor]) + struct.pack("!H", build) + b"\x00" + extras


DEX_FEATURES = [
    (FEATURE_SET, 0, 0),
    (0x0003, 0, 4),
    (0x0005, 0, 0),
    (0x1D4B, 0, 0),
    (0x0020, 0x20, 0),
    (0x1004, 0, 3),
    (0x2202, 0, 1),
    (0x8061, 0, 0),
    (0x8100, 0, 0),
]

DISCOVERY_CASES = [
    (
        "a mouse behind a receiver",
        (4, 2),
        DEX_FEATURES,
        {
            **name_replies("PRO X 2 DEX"),
            (0x0005, 2): bytes([3]),
            **firmware_replies(
                [
                    firmware_entry(0, "MPM", 0x29, 0x01, 0x0032),
                    firmware_entry(1, "BL1", 0x41, 0x00, 0x0000),
                    bytes([2, 0x88]),
                ]
            ),
        },
    ),
    (
        "a name longer than one reply, and a hidden feature",
        (4, 5),
        [(FEATURE_SET, 0, 0), (0x0005, 0, 0), (0x00C2, 0x40, 0), (0x0003, 0, 2)],
        {
            **name_replies("PRO X Wireless Gaming Headset"),
            # HID++ 2.0 has no kind for a headset: Solaar reads none.
            (0x0005, 2): bytes([0x08]),
            **firmware_replies([firmware_entry(0, "U1 ", 0x02, 0x10, 0x0045, b"\x01\x02")]),
        },
    ),
    (
        "a keyboard with no firmware feature",
        (4, 5),
        [(FEATURE_SET, 0, 0), (0x0005, 0, 0), (0x1B04, 0, 5)],
        {**name_replies("G915 TKL"), (0x0005, 2): bytes([0])},
    ),
    (
        "no name feature",
        (2, 0),
        [(FEATURE_SET, 0, 0), (0x1000, 0, 0)],
        {},
    ),
]


def firmware_json(info):
    return [info.kind.name.lower(), info.name, info.version, info.extras.hex() if info.extras else None]


def discovery():
    vectors = []
    for case, protocol, features, replies in DISCOVERY_CASES:
        fake = FakeDevice(protocol, features, replies)
        device = paired(fake)
        table = [[f"{int(feature):04x}", index] for feature, index in device.features.enumerate()]
        flags = {f"{int(f):04x}": [device.features.flags.get(f, 0), device.features.version.get(f, 0)] for f, _i in device.features.enumerate()}
        name = hidpp20.Hidpp20().get_name(device) if 0x0005 in [f for f, _x, _y in features] else None
        kind = hidpp20.Hidpp20().get_kind(device) if 0x0005 in [f for f, _x, _y in features] else None
        firmware = hidpp20.Hidpp20().get_firmware(device) if 0x0003 in [f for f, _x, _y in features] else None
        vectors.append(
            {
                "case": case,
                "exchanges": fake.log,
                "features": [[fid, index, *flags[fid]] for fid, index in table],
                "name": name,
                "kind": str(kind) if kind is not None else None,
                "firmware": [firmware_json(f) for f in firmware] if firmware else [],
            }
        )
    return vectors


def main():
    if VERSION != EXPECTED_VERSION:
        sys.exit(f"Solaar {VERSION} is installed; this tool reads {EXPECTED_VERSION}")
    golden = {
        "solaar": VERSION,
        "generated_by": "tools/golden/solaar.py",
        "discovery": discovery(),
    }
    OUT.write_text(json.dumps(golden, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"solaar golden: wrote {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
