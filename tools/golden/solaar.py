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
import socket
import tempfile

# Solaar translates its names when imported: read them untranslated.
os.environ["LANGUAGE"] = "C"
os.environ["LC_ALL"] = "C"
# Solaar finds its configuration file when imported. Point it at an empty
# directory, so nothing here can read or write the user's.
os.environ["XDG_CONFIG_HOME"] = tempfile.mkdtemp(prefix="famulus-golden-")

import importlib.metadata  # noqa: E402
import json  # noqa: E402
import struct  # noqa: E402
import sys  # noqa: E402
from pathlib import Path  # noqa: E402

from logitech_receiver import base, base_usb, common, descriptors, exceptions, hidpp10, hidpp10_constants, hidpp20  # noqa: E402
from logitech_receiver import device as solaar_device  # noqa: E402
from logitech_receiver import notifications as solaar_notifications  # noqa: E402
from logitech_receiver import receiver as solaar_receiver  # noqa: E402
from logitech_receiver import settings as solaar_settings  # noqa: E402
from logitech_receiver import settings_templates  # noqa: E402
from logitech_receiver import settings_validator  # noqa: E402
from logitech_receiver import special_keys  # noqa: E402
from solaar import configuration  # noqa: E402

# And every device gets an empty persister, so Solaar's saved values play no
# part. It's falsy, so Solaar never writes to it, but its settings check can
# still ask it what it holds.
configuration.persister = lambda device: {}

#: The computer's name, as change-host sees it: a fixed one, so the vectors
#: never carry the real one.
HOST_NAME = "famulus-host"
socket.gethostname = lambda: HOST_NAME + ".example"

EXPECTED_VERSION = "1.1.20"
VERSION = importlib.metadata.version("solaar")
ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / f"crates/drivers/tests/golden/solaar-{EXPECTED_VERSION}.json"

ROOT_FEATURE = 0x0000
FEATURE_SET = 0x0001
#: The data of a long reply, after its header: what Solaar's request returns.
REPLY_LEN = 16
#: The data of a short reply.
SHORT_REPLY_LEN = 3
#: HID++ 1.0 error codes the fakes answer with.
INVALID_ADDRESS = 0x02
#: HID++ 2.0's error 2.
INVALID_ARGUMENT = 0x02
UNKNOWN_DEVICE = 0x08


class Script(Exception):
    """A request the fake device has no scripted reply for."""


def hexs(data):
    return bytes(data).hex()


def padded(data, length=REPLY_LEN):
    data = bytes(data)
    if len(data) > length:
        raise Script(f"a reply of {len(data)} bytes, not {length}: {data.hex()}")
    return data + bytes(length - len(data))


class FakeDevice:
    """A HID++ endpoint: a device, or a receiver at index 0xFF.

    For HID++ 2.0, `features` lists (feature ID, flags, version) from index 1
    (the root feature is index 0), and `replies` answers by (feature,
    function). For HID++ 1.0, `registers` answers by (sub-ID, address, first
    parameter or None). A reply is bytes, a function of the parameters giving
    bytes, or an int: a HID++ 2.0 or 1.0 error code.
    """

    def __init__(self, protocol=(4, 5), features=(), replies=None, registers=None):
        self.protocol = protocol
        self.table = [(ROOT_FEATURE, 0, 0)] + list(features)
        self.replies = dict(replies or {})
        self.registers = dict(registers or {})
        self.log = []

    def register_call(self, sub_id, address, params, return_error):
        key = (sub_id, address, params[0] if params else None)
        reply = self.registers.get(key, self.registers.get((sub_id, address, None)))
        if reply is None:
            raise Script(f"no reply for register {sub_id:02x} {address:02x} ({params.hex()})")
        if callable(reply):
            reply = reply(params)
        entry = {"sub_id": f"{sub_id:02x}", "address": f"{address:02x}", "params": hexs(params)}
        if isinstance(reply, int):
            entry["error"] = reply
            self.log.append(entry)
            return hidpp10_constants.ErrorCode(reply) if return_error else None
        # A long read answers long; everything else answers short.
        reply = padded(reply, REPLY_LEN if sub_id == 0x83 else SHORT_REPLY_LEN)
        entry["reply"] = hexs(reply)
        self.log.append(entry)
        return reply

    def index(self, feature):
        for i, (fid, _flags, _version) in enumerate(self.table):
            if fid == feature:
                return i
        return None

    def feature_call(self, index, function, params, no_reply=False):
        if index >= len(self.table):
            raise Script(f"feature index {index} is past the table")
        feature, _flags, _version = self.table[index]
        if no_reply:
            # Sent, and not waited for.
            self.log.append({"feature": f"{feature:04x}", "function": function, "params": hexs(params), "no_reply": True})
            return None
        if feature == ROOT_FEATURE and function == 0:
            wanted = struct.unpack("!H", params[:2])[0]
            at = self.index(wanted)
            reply = bytes([at, self.table[at][1], self.table[at][2]]) if at else bytes(3)
        elif feature == FEATURE_SET and function == 0:
            reply = bytes([len(self.table) - 1])
        elif feature == FEATURE_SET and function == 1:
            fid, flags, version = self.table[params[0]]
            # A version 0 feature set reports no versions: the root does.
            if self.table[self.index(FEATURE_SET)][2] == 0:
                version = 0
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
            return self.devices[devnumber].register_call(request_id >> 8, request_id & 0xFF, data, return_error)
        return self.devices[devnumber].feature_call(request_id >> 8, (request_id >> 4) & 0x0F, data, no_reply)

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
    (FEATURE_SET, 0, 2),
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
        [(FEATURE_SET, 0, 2), (0x0005, 0, 0), (0x00C2, 0x40, 0), (0x0003, 0, 2)],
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
        [(FEATURE_SET, 0, 2), (0x0005, 0, 0), (0x1B04, 0, 5)],
        {**name_replies("G915 TKL"), (0x0005, 2): bytes([0])},
    ),
    (
        "no name feature",
        (2, 0),
        [(FEATURE_SET, 0, 2), (0x1000, 0, 0)],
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
        # Solaar keeps the feature set's index from the root's reply, and
        # drops its version, which says whether the feature set reports
        # versions at all. Famulus keeps it.
        flags[f"{FEATURE_SET:04x}"][1] = fake.table[fake.index(FEATURE_SET)][2]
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


# Battery

#: Solaar's battery statuses in Famulus's states.
BATTERY_STATES = {
    "DISCHARGING": "discharging",
    "RECHARGING": "charging",
    "ALMOST_FULL": "charging",
    "SLOW_RECHARGE": "charging",
    "FULL": "full",
}


def battery_json(battery):
    """Solaar's Battery in Famulus form: the level in percent (an
    approximation by its value), the state and the voltage; null for none,
    or for a level outside 0-100."""
    if battery is None:
        return None
    level = None if battery.level is None else int(battery.level)
    if level is not None and not 0 <= level <= 100:
        return None
    status = battery.status
    state = BATTERY_STATES.get(status.name, "unknown") if status is not None else "unknown"
    return {"level": level, "state": state, "voltage_mv": battery.voltage}


def status(level, next_level, state):
    return bytes([level, next_level, state])


def volts(millivolts, flags):
    return struct.pack(">HB", millivolts, flags)


STATUS, VOLTAGE, UNIFIED, ADC = 0x1000, 0x1001, 0x1004, 0x1F20

#: (case, the device's features, its replies); HID++ 2.0.
BATTERY_READS = [
    ("0x1000: discharging", [(STATUS, 0, 0)], {(STATUS, 0): status(50, 20, 0x00)}),
    ("0x1000: no level, recharging", [(STATUS, 0, 0)], {(STATUS, 0): status(0, 0, 0x01)}),
    ("0x1000: almost full", [(STATUS, 0, 0)], {(STATUS, 0): status(90, 0, 0x02)}),
    ("0x1000: full", [(STATUS, 0, 0)], {(STATUS, 0): status(100, 0, 0x03)}),
    ("0x1000: slow recharge", [(STATUS, 0, 0)], {(STATUS, 0): status(40, 30, 0x04)}),
    ("0x1000: an invalid battery", [(STATUS, 0, 0)], {(STATUS, 0): status(30, 0, 0x05)}),
    ("0x1000: an unknown status", [(STATUS, 0, 0)], {(STATUS, 0): status(30, 0, 0x09)}),
    ("0x1000: past 100", [(STATUS, 0, 0)], {(STATUS, 0): status(200, 0, 0x00)}),
    ("0x1001: discharging", [(VOLTAGE, 0, 0)], {(VOLTAGE, 0): volts(3900, 0x00)}),
    ("0x1001: a half, rounded to even", [(VOLTAGE, 0, 0)], {(VOLTAGE, 0): volts(3823, 0x00)}),
    ("0x1001: charging", [(VOLTAGE, 0, 0)], {(VOLTAGE, 0): volts(4000, 0x80)}),
    ("0x1001: fast charging", [(VOLTAGE, 0, 0)], {(VOLTAGE, 0): volts(4000, 0x88)}),
    ("0x1001: charged", [(VOLTAGE, 0, 0)], {(VOLTAGE, 0): volts(4180, 0x81)}),
    ("0x1001: slow charging", [(VOLTAGE, 0, 0)], {(VOLTAGE, 0): volts(3900, 0x90)}),
    ("0x1001: critical", [(VOLTAGE, 0, 0)], {(VOLTAGE, 0): volts(3600, 0x20)}),
    ("0x1001: above the table", [(VOLTAGE, 0, 0)], {(VOLTAGE, 0): volts(4300, 0x00)}),
    ("0x1001: below the table", [(VOLTAGE, 0, 0)], {(VOLTAGE, 0): volts(3400, 0x00)}),
    ("0x1001: below the table, critical", [(VOLTAGE, 0, 0)], {(VOLTAGE, 0): volts(3400, 0x20)}),
    ("0x1004: a percentage", [(UNIFIED, 0, 3)], {(UNIFIED, 1): bytes([75, 4, 0x00, 0])}),
    ("0x1004: approximately full, charged", [(UNIFIED, 0, 3)], {(UNIFIED, 1): bytes([0, 8, 0x03, 0])}),
    ("0x1004: approximately low, recharging", [(UNIFIED, 0, 3)], {(UNIFIED, 1): bytes([0, 2, 0x01, 0])}),
    ("0x1004: approximately critical", [(UNIFIED, 0, 3)], {(UNIFIED, 1): bytes([0, 1, 0x00, 0])}),
    ("0x1004: empty", [(UNIFIED, 0, 3)], {(UNIFIED, 1): bytes([0, 0, 0x00, 0])}),
    ("0x1004: an unknown status", [(UNIFIED, 0, 3)], {(UNIFIED, 1): bytes([60, 4, 0x08, 0])}),
    ("0x1F20: discharging", [(ADC, 0, 0)], {(ADC, 0): volts(3950, 0x01)}),
    ("0x1F20: charging", [(ADC, 0, 0)], {(ADC, 0): volts(4100, 0x03)}),
    ("0x1F20: no measurement", [(ADC, 0, 0)], {(ADC, 0): volts(0, 0x00)}),
    ("0x1F20: an inactive headset", [(ADC, 0, 0)], {(ADC, 0): 0x05}),
    (
        "two sources: the first in Solaar's order",
        [(UNIFIED, 0, 3), (STATUS, 0, 0)],
        {(STATUS, 0): status(60, 50, 0x00)},
    ),
    ("no battery", [(0x0005, 0, 0)], {}),
]

#: (case, the descriptor's registers, the device's register replies); HID++ 1.0.
BATTERY_REGISTER_READS = [
    ("0x07: full", [0x07], {(0x81, 0x07, None): bytes([7, 0x00])}),
    ("0x07: good, recharging", [0x07], {(0x81, 0x07, None): bytes([5, 0x21])}),
    ("0x07: low, charged", [0x07], {(0x81, 0x07, None): bytes([3, 0x22])}),
    ("0x07: critical", [0x07], {(0x81, 0x07, None): bytes([1, 0x00])}),
    ("0x07: charging, no level", [0x07], {(0x81, 0x07, None): bytes([0, 0x21])}),
    ("0x07: an unknown charging byte", [0x07], {(0x81, 0x07, None): bytes([5, 0x10])}),
    ("0x07: refused", [0x07], {(0x81, 0x07, None): INVALID_ADDRESS}),
    ("0x0D: discharging", [0x0D], {(0x81, 0x0D, None): bytes([64, 0, 0x30])}),
    ("0x0D: recharging", [0x0D], {(0x81, 0x0D, None): bytes([50, 0, 0x50])}),
    ("0x0D: full", [0x0D], {(0x81, 0x0D, None): bytes([100, 0, 0x90])}),
    ("0x0D: past 100", [0x0D], {(0x81, 0x0D, None): bytes([120, 0, 0x30])}),
    ("0x0D: an unknown status", [0x0D], {(0x81, 0x0D, None): bytes([80, 0, 0x00])}),
    ("neither listed: 0x0D answers", [], {(0x81, 0x0D, None): bytes([30, 0, 0x30])}),
    (
        "neither listed: 0x07 answers",
        [],
        {(0x81, 0x0D, None): INVALID_ADDRESS, (0x81, 0x07, None): bytes([5, 0x00])},
    ),
    (
        "neither listed: neither answers",
        [],
        {(0x81, 0x0D, None): INVALID_ADDRESS, (0x81, 0x07, None): INVALID_ADDRESS},
    ),
]


def without_lookups(log):
    """The exchanges other than root and feature-set lookups: Solaar finds
    features one by one, where Famulus has the table from discovery."""
    return [e for e in log if e.get("feature") not in ("0000", "0001")]


def battery():
    vectors = []
    for case, features, replies in BATTERY_READS:
        fake = FakeDevice((4, 5), [(FEATURE_SET, 0, 0)] + features, replies)
        reading = battery_json(paired(fake).battery())
        vectors.append(
            {
                "case": case,
                "protocol": "4.5",
                "features": [[f"{fid:04x}", i + 1, flags, version] for i, (fid, flags, version) in enumerate(fake.table[1:])],
                "registers": [],
                "exchanges": without_lookups(fake.log),
                "battery": reading,
                "kept": [],
            }
        )
    for case, registers, replies in BATTERY_REGISTER_READS:
        fake = FakeDevice((1, 0), registers=replies)
        device = paired(fake)
        device.registers = list(registers)
        reading = battery_json(device.battery())
        vectors.append(
            {
                "case": case,
                "protocol": "1.0",
                "features": [],
                "registers": list(registers),
                "exchanges": fake.log,
                "battery": reading,
                # The registers Solaar knows the device has, after the read.
                "kept": [int(r) for r in device.registers],
            }
        )
    return vectors


SOLAR = 0x4301

#: A device with every battery feature that broadcasts, after the feature set.
EVENT_FEATURES = [(STATUS, 0, 0), (VOLTAGE, 0, 0), (UNIFIED, 0, 3), (ADC, 0, 0), (SOLAR, 0, 0)]


def solar(charge, lux, adc=0x0672, good=b"GOOD"):
    return struct.pack("!BHH", charge, lux, adc) + good


def feature_event(feature, address, data):
    """A long report from slot 1: the feature's index, then the address."""
    index = 2 + [f for f, _flags, _version in EVENT_FEATURES].index(feature)
    return bytes([0x11, 0x01, index, address]) + bytes(data).ljust(16, b"\0")


def register_event(sub_id, address, d0, d1):
    return bytes([0x10, 0x01, sub_id, address, d0, d1, 0x00])


#: (case, report). The device had 70%, discharging, before each.
BATTERY_EVENTS = [
    ("0x1000: an event", feature_event(STATUS, 0x00, status(60, 50, 0x00))),
    ("0x1000: no level: the last stays", feature_event(STATUS, 0x00, status(0, 0, 0x00))),
    ("0x1000: no level, charging: inferred", feature_event(STATUS, 0x00, status(0, 0, 0x01))),
    ("0x1000: a spurious status", feature_event(STATUS, 0x10, status(60, 50, 0x00))),
    ("0x1001: an event", feature_event(VOLTAGE, 0x00, volts(3900, 0x80))),
    ("0x1004: an event", feature_event(UNIFIED, 0x00, bytes([80, 4, 0x01, 0]))),
    ("0x1004: another function", feature_event(UNIFIED, 0x10, bytes([80, 4, 0x01, 0]))),
    ("0x1F20: a measurement", feature_event(ADC, 0x00, volts(3950, 0x01))),
    ("0x1F20: inactive", feature_event(ADC, 0x00, volts(0, 0x00))),
    ("0x4301: in a drawer", feature_event(SOLAR, 0x00, solar(77, 0))),
    ("0x4301: in the light", feature_event(SOLAR, 0x10, solar(77, 300))),
    ("0x4301: in the dark", feature_event(SOLAR, 0x10, solar(77, 100))),
    ("0x4301: the light check button", feature_event(SOLAR, 0x20, solar(77, 300))),
    ("0x4301: not good", feature_event(SOLAR, 0x00, solar(77, 300, good=b"BAD!"))),
]

#: (case, report): a HID++ 1.0 device's battery notifications.
BATTERY_REGISTER_EVENTS = [
    ("0x07: an event", register_event(0x07, 0x05, 0x21, 0x00)),
    ("0x07: charging, no level", register_event(0x07, 0x00, 0x21, 0x00)),
    ("0x0D: an event", register_event(0x0D, 64, 0x00, 0x30)),
    ("0x0D: no status", register_event(0x0D, 64, 0x00, 0x00)),
]


def battery_events():
    vectors = []
    cases = [(case, report, (4, 5)) for case, report in BATTERY_EVENTS]
    cases += [(case, report, (1, 0)) for case, report in BATTERY_REGISTER_EVENTS]
    for case, report, protocol in cases:
        features = [(FEATURE_SET, 0, 0)] + EVENT_FEATURES if protocol >= (2, 0) else []
        fake = FakeDevice(protocol, features, {(SOLAR, 0): b""})
        device = paired(fake)
        device.protocol  # pinged now, not while processing
        previous = common.Battery(70, None, common.BatteryStatus.DISCHARGING, None)
        device.battery_info = previous
        changes = []
        device.changed = lambda active=None, alert=None, reason=None, push=False: changes.append(active)
        notification = base.make_notification(report[0], report[1], report[2:])
        solaar_notifications.process(device, notification)
        vector = {
            "case": case,
            "protocol": f"{protocol[0]}.{protocol[1]}",
            "features": [[f"{fid:04x}", i + 1, flags, version] for i, (fid, flags, version) in enumerate(fake.table[1:])],
            "report": report.hex(),
            "previous": battery_json(previous),
            "exchanges": without_lookups(fake.log),
            "inactive": False in changes,
        }
        if device.battery_info is not previous:
            vector["battery"] = battery_json(device.battery_info)
        vectors.append(vector)
    return vectors


# Settings

#: Solaar's setting classes Famulus leaves out (m1-logitech, "Scope
#: boundaries"): those that need Centurion; those that divert input to
#: Solaar's rules, wheels' included; per-key lighting; and Solaar's software
#: RGB control on 0x8071.
DIVERTING = {"DivertKeys", "DivertCrown", "DivertGkeys", "Gesture2Divert", "SpeedChange"}
WHEEL_MODES = {"LowresMode", "HiresMode", "ThumbMode"}
RGB_CONTROL = {
    "RGBControl",
    "RGBEffectSetting",
    "RGBIdleEffect",
    "RGBIdleTimeout",
    "RGBSleepTimeout",
    "RgbStartupAnimation",
    "RgbShutdownAnimation",
}


def excluded(sclass):
    centurion = sclass.name.startswith(("headset-", "headset_", "logivoice-"))
    left_out = DIVERTING | WHEEL_MODES | RGB_CONTROL | {"PerKeyLighting"}
    return centurion or sclass.__name__ in left_out


def classes():
    """Solaar's setting classes, in its order, and whether Famulus ports each."""
    return [
        [sclass.__name__, sclass.name, "excluded" if excluded(sclass) else "ported"]
        for sclass in settings_templates.SETTINGS
    ]


def unwrap(paragraph):
    """A paragraph's lines joined: with a space, and a full stop first where
    a line that doesn't end a sentence meets one that starts another."""
    lines = paragraph.split("\n")
    out = lines[0]
    for line in lines[1:]:
        ends = not out or out.rstrip()[-1] in ".!?:,;"
        if not ends and line[:1].isupper():
            out += "."
        out += " " + line
    return out


def description(text):
    """Solaar's description, unwrapped: a single line break joins, a blank line stays."""
    return "\n\n".join(unwrap(part) for part in (text or "").split("\n\n"))


KINDS = {
    settings_validator.Kind.TOGGLE: "toggle",
    settings_validator.Kind.CHOICE: "choice",
    settings_validator.Kind.RANGE: "range",
    settings_validator.Kind.MAP_CHOICE: "choice_map",
    settings_validator.Kind.PACKED_RANGE: "multi_range",
    settings_validator.Kind.MULTIPLE_TOGGLE: "choice_map",
    settings_validator.Kind.MULTIPLE_RANGE: "multi_range",
    settings_validator.Kind.HETERO: "effect",
}

#: Solaar's settings that aren't instances of their class: the class that
#: builds them.
BUILT_BY = {"_AnalogButtonSetting": "AnalogButtonTuning"}

#: Maps whose keys all have the same choices, given once.
SHARED_CHOICES = {"persistent-remappable-keys"}

#: Solaar's tables of shared choices, by name. A spec names its table, and
#: each table is in the vectors once.
CHOICE_TABLES = ("KEYS_KEYS_CONSUMER", "KEYS_KEYS_MOUSE_HSCROLL")
TABLES = {}


def table_json(setting, choices):
    name = next(n for n in CHOICE_TABLES if getattr(special_keys, n) is choices)
    TABLES.setdefault(name, [choice_json(setting, c) for c in choices])
    return {"table": name}

#: A map of toggles: each key's choices.
ON_OFF = [[True, "On"], [False, "Off"]]

#: Report rates are in Hz in Famulus, by Solaar's choices: intervals in ms,
#: and for the extended rates 8 ms down to 125 us.
REPORT_RATES = {
    "report_rate": {1: 1000, 2: 500, 3: 333, 4: 250, 5: 200, 6: 167, 7: 143, 8: 125},
    "report_rate_extended": {0: 125, 1: 250, 2: 500, 3: 1000, 4: 2000, 5: 4000, 6: 8000},
}


def choice_json(setting, choice):
    """A choice as Famulus offers it: [value, label]."""
    rates = REPORT_RATES.get(setting.name)
    if rates:
        return [rates[int(choice)], f"{rates[int(choice)]} Hz"]
    return [int(choice), str(choice)]


def spec_json(setting):
    """A setting's spec, in Famulus form, as far as Solaar says it."""
    name = getattr(setting, "solaar_class", type(setting).__name__)
    spec = {
        "class": BUILT_BY.get(name, name),
        "id": setting.name,
        "label": setting.label,
        "description": description(setting.description),
        "kind": KINDS[setting.kind],
    }
    if setting.kind == settings_validator.Kind.CHOICE:
        spec["choices"] = [choice_json(setting, c) for c in setting.choices]
    if setting.kind == settings_validator.Kind.RANGE:
        spec["minimum"], spec["maximum"] = setting.range
    if setting.kind == settings_validator.Kind.MAP_CHOICE:
        keys = setting._validator.choices
        spec["keys"] = [[int(k), str(k)] for k in keys]
        if setting.name in SHARED_CHOICES:
            spec["choices"] = table_json(setting, next(iter(keys.values())))
        else:
            spec["key_choices"] = [[int(k), [choice_json(setting, c) for c in keys[k]]] for k in keys]
    if setting.kind == settings_validator.Kind.PACKED_RANGE:
        validator = setting._validator
        spec["keys"] = [[int(k), str(k)] for k in validator.keys]
        spec["minimum"], spec["maximum"] = validator.min_value, validator.max_value
    if setting.kind == settings_validator.Kind.MULTIPLE_TOGGLE:
        spec["keys"] = [[int(k), key_label(setting, k)] for k in setting._validator.options]
        spec["choices"] = ON_OFF
    if setting.kind == settings_validator.Kind.MULTIPLE_RANGE:
        spec["keys"] = [list(k) for k in setting.keys]
        spec["minimum"], spec["maximum"] = setting.range
    if isinstance(setting, settings_templates.LEDZoneSetting):
        spec["label"] = zone_label(setting)
        spec["effects"] = [effect_json(setting, int(c)) for c in effect_choices(setting)]
    return spec


def zone_of(setting):
    """A zone setting's zone, by the index its requests start with."""
    return setting._device.led_effects.zones[setting._rw.prefix[0]]


def zone_label(setting):
    """Solaar's label, with the location's number where Solaar has no name
    for it and shows "LEDs None"."""
    zone = zone_of(setting)
    named = hidpp20.LEDZoneLocations[int(zone.location)]
    return f"LEDs {named}" if named is not None else f"LEDs {int(zone.location)}"


def effect_choices(setting):
    """The effects a zone offers that Solaar knows, as its ID field lists them."""
    return setting.possible_fields[0]["choices"]


PARAM_KINDS = {
    solaar_settings.Kind.COLOR: "color",
    solaar_settings.Kind.RANGE: "range",
    solaar_settings.Kind.CHOICE: "choice",
}


def effect_fields(setting, effect):
    """An effect's parameters, as the fields Solaar shows for it, in order;
    each with its range, the effect's own where it has one, and default."""
    entry = hidpp20.LEDEffects[effect]
    defaults = entry[2] if len(entry) > 2 else {}
    ranges = entry[3] if len(entry) > 3 else {}
    out = []
    for field in setting.possible_fields[1:]:
        name = field["name"]
        if name not in entry[1]:
            continue
        low, high = ranges.get(name, (field.get("min", 0), field.get("max", 0)))
        out.append((field, low, high, defaults.get(name)))
    return out


def effect_json(setting, effect):
    params = []
    for field, low, high, default in effect_fields(setting, effect):
        param = {"key": field["name"], "label": field["label"], "kind": PARAM_KINDS[field["kind"]], "minimum": 0, "maximum": 0}
        if field["kind"] == solaar_settings.Kind.RANGE:
            param["minimum"], param["maximum"] = low, high
        if field["kind"] == solaar_settings.Kind.CHOICE:
            param["choices"] = [[int(c), str(c)] for c in field["choices"]]
        if default is not None:
            param["default"] = default
        params.append(param)
    return {"value": effect, "label": str(hidpp20.LEDEffects[effect][0]), "params": params}


def effect_value_json(value):
    """An effect in Famulus form: its ID, and each of its parameters, colours
    as #rrggbb. An effect Solaar doesn't know has no form."""
    if value.ID is None:
        raise ValueError("an effect Solaar doesn't know")
    out = {"effect": int(value.ID)}
    for param in hidpp20.LEDEffects[int(value.ID)][1]:
        number = int(getattr(value, str(param), 0))
        out[str(param)] = f"#{number:06x}" if str(param) == "color" else number
    return out


def effect_writes(setting, current):
    """Each effect the zone offers with sample parameters (a colour, each
    range at its default or lowest, each choice at its second), then the
    current effect with its colour, or else its first range, changed."""
    values = []
    for choice in effect_choices(setting):
        params = {}
        for field, low, _high, default in effect_fields(setting, int(choice)):
            if field["kind"] == solaar_settings.Kind.COLOR:
                params[field["name"]] = 0x0080FF
            elif field["kind"] == solaar_settings.Kind.RANGE:
                params[field["name"]] = low if default is None else default
            else:
                params[field["name"]] = 1
        values.append(hidpp20.LEDEffectSetting(ID=choice, **params))
    if current is not None:
        params = {str(p): getattr(current, str(p)) for p in hidpp20.LEDEffects[int(current.ID)][1]}
        fields = effect_fields(setting, int(current.ID))
        if "color" in params:
            params["color"] = 0xFF8000
        else:
            field, _low, high, _default = next(f for f in fields if f[0]["kind"] == solaar_settings.Kind.RANGE)
            params[field["name"]] = high
        values.append(hidpp20.LEDEffectSetting(ID=current.ID, **params))
    return values


def key_label(setting, key):
    """A toggle's label, as Solaar's window shows it: its label from the
    setting's labels, or else its name. A gesture without a label is named by
    its GestureId, where Solaar shows the bare number."""
    if isinstance(key, hidpp20.Gesture):
        label = setting._labels.get(key.gesture, (None, None))[0]
        return label or key.gesture.name.replace("_", " ").capitalize()
    label = getattr(setting, "_labels", {}).get(key, (None, None))[0]
    return label or str(key)


def value_json(value, setting=None):
    """A value in Famulus form: Solaar's numbers for its named ones, report
    rates in Hz, and a map as [key, value] pairs."""
    if isinstance(value, bool) or value is None:
        return value
    if isinstance(value, hidpp20.LEDEffectSetting):
        return effect_value_json(value)
    if isinstance(value, dict):
        return [[map_key(k), v if isinstance(v, bool) else int(v)] for k, v in value.items()]
    if setting is not None and setting.name in REPORT_RATES:
        return REPORT_RATES[setting.name][int(value)]
    return int(value)


def map_key(key):
    """A map's key: a sub-item's name, or else Solaar's number."""
    return key if isinstance(key, str) else int(key)


def echo(params):
    return params


def writes_for(setting, current):
    """What the vectors write: both toggle states, every choice, and a
    range's bounds, middle and current value."""
    if setting.kind == settings_validator.Kind.TOGGLE:
        return [True, False]
    if setting.kind == settings_validator.Kind.CHOICE:
        return [int(c) for c in setting.choices]
    if setting.kind == settings_validator.Kind.MULTIPLE_TOGGLE:
        # Each key in turn switched; the rest stay.
        return [{**current, int(k): not current.get(int(k), False)} for k in setting._validator.options]
    if setting.kind == settings_validator.Kind.PACKED_RANGE:
        # Every band at its bounds, and one band moved.
        validator = setting._validator
        bands = range(validator.count)
        return [
            {n: validator.min_value for n in bands},
            {n: validator.max_value for n in bands},
            {**current, 0: validator.max_value},
        ]
    if setting.kind == settings_validator.Kind.HETERO:
        return effect_writes(setting, current)
    if setting.kind == settings_validator.Kind.MULTIPLE_RANGE:
        # Every sub-item at its bounds, and the first moved.
        low, high = setting.range
        names = [name for name, _ in setting.keys]
        return [{n: low for n in names}, {n: high for n in names}, {**current, names[0]: high}]
    if setting.kind == settings_validator.Kind.MAP_CHOICE:
        # Each key in turn takes its first other choice, and its last if
        # that's another; the rest stay.
        values = []
        for key, choices in setting._validator.choices.items():
            others = [int(c) for c in choices if int(c) != current.get(int(key))]
            for other in dict.fromkeys(others[:1] + others[-1:]):
                values.append({**current, int(key): other})
        return values
    low, high = setting.range
    values = [low, high, (low + high) // 2]
    if current is not None and current not in values:
        values.append(current)
    return values


def forget(built, reading=False):
    """Clears Solaar's cached values. Famulus keeps none: a setting that needs
    another's value (the ratchet torque its ratchet's) reads it every time.

    Solaar keeps a backlight's state, and what a key is mapped to: the
    backlight is read again, a reprogrammable key asks again, and
    before a read, the persistent keys are queried again in full, as Solaar
    does on first use. Famulus knows its keys from the build, and so writes
    without asking first."""
    for setting in built:
        setting._value = None
        # Solaar reads a backlight's state once and keeps it; Famulus reads
        # it for each read and write.
        device = getattr(setting, "_device", None)
        if device is not None:
            device._backlight = None
        if isinstance(setting, settings_templates.ReprogrammableKeys):
            for key in setting._device.keys.keys:
                if key is not None:
                    key._mapped_to = key._mapping_flags = None
        if reading and isinstance(setting, settings_templates.PersistentRemappableAction):
            remap_keys = setting._device.remap_keys
            remap_keys.keys = [None] * len(remap_keys.keys)


class Part:
    """One button of Solaar's force-sensing setting, which Famulus splits into
    a range per button.

    With more than one button, Solaar 1.1.20 checks a write with a method its
    buttons don't have (acceptable_current_key), and fails. A part checks it
    as Solaar does for a single button (acceptable_current)."""

    solaar_class = "ForceSensing"
    kind = settings_validator.Kind.RANGE

    def __init__(self, setting, key, name, label):
        button = setting._device_object[key]
        self.setting, self.key = setting, key
        self.name, self.label, self.description = name, label, setting.description
        self.range = (button.min_value, button.max_value)
        self._value = None

    def read(self, cached=False):
        self.setting._value = {}
        return self.setting.read_key(self.key, cached=False)

    def write(self, value, save=False):
        self.setting._value = {}
        self.setting.acceptable = "acceptable_current"
        return self.setting.write_key_value(self.key, value, save=False)


class ParamPart:
    """One parameter of Solaar's gesture2-params, which Famulus splits into a
    setting per parameter, read and written by the parameter's own index as
    Solaar's Param object does. Solaar's setting asks for (index << 1) | 0xFF
    when reading, which is parameter 0 whatever the parameter."""

    solaar_class = "Gesture2Params"
    kind = settings_validator.Kind.MULTIPLE_RANGE

    def __init__(self, setting, param):
        self.setting, self.param = setting, param
        self.name = f"{setting.name}-{param.param.name.lower().replace('_', '-')}"
        label, tooltip = setting._labels.get(param.param, (None, None))
        self.label = label or str(param)
        self.description = tooltip or setting.description
        subs = param.sub_params
        self.keys = [(sub.id, setting._labels_sub.get(sub.id, (None, None))[0] or sub.id) for sub in subs]
        ranges = {(sub.minimum, sub.maximum) for sub in subs}
        assert len(ranges) == 1, f"{self.name}'s sub-items have ranges {ranges}"
        self.range = ranges.pop()
        self._value = None

    def read(self, cached=False):
        reply = self.setting._rw.read(self.setting._device, bytes([self.param.index, 0xFF]))
        if not reply:
            raise ValueError(f"no value for {self.name}")
        return self.setting._validator.validate_read_item(reply, self.param)

    def write(self, value, save=False):
        data = self.setting._validator.prepare_write_item(self.param, value)
        return self.setting._rw.write(self.setting._device, data) or None


def split(built):
    """Solaar's settings as Famulus has them: force-sensing a range per
    button, where there's more than one, and gesture2-params a setting per
    parameter. Getting a button's range reads it."""
    out = []
    for setting in built:
        if isinstance(setting, settings_templates.Gesture2Params):
            out.extend(ParamPart(setting, param) for param in setting._validator.items)
        elif not isinstance(setting, settings_templates.ForceSensing):
            out.append(setting)
        elif len(setting._device_object) == 1:
            out.append(Part(setting, 0, setting.name, setting.label))
        else:
            for key in setting._device_object:
                out.append(Part(setting, key, f"{setting.name}-{key}", f"Force Sensing Button {key + 1}"))
    return out


def exercise(fake, built, writing=True):
    """Reads each setting, then writes it unless `writing` is false: the
    requests, and what Solaar makes of each."""
    reads, writes = [], []
    for setting in built:
        forget(built, reading=True)
        fake.log = []
        validator = getattr(setting, "_validator", None)
        if isinstance(validator, settings_validator.HeteroValidator) and not validator.readable:
            # A zone that can't report its effect: Solaar asks it anyway and
            # drops the answer. Famulus doesn't ask.
            reads.append({"setting": setting.name, "value": None, "exchanges": []})
            if writing:
                writes += write_all(fake, built, setting, None)
            continue
        try:
            value = setting.read(cached=False)
            read = {"setting": setting.name, "value": value_json(value, setting)}
            if isinstance(value, dict):
                value = {map_key(k): v if isinstance(v, bool) else int(v) for k, v in value.items()}
        except Exception:  # an answer that isn't a value: Solaar's assertion
            value = None
            read = {"setting": setting.name, "error": True}
        read["exchanges"] = without_lookups(fake.log)
        reads.append(read)
        if "error" in read or not writing:
            continue
        writes += write_all(fake, built, setting, value)
    return reads, writes


def write_all(fake, built, setting, current):
    """Writes each value writes_for gives: the requests, and whether Solaar
    took each."""
    writes = []
    for wanted in writes_for(setting, current):
        forget(built)
        fake.log = []
        try:
            ok = setting.write(wanted, save=False) is not None
        except exceptions.FeatureCallError:
            ok = False
        entry = {"setting": setting.name, "value": value_json(wanted, setting), "exchanges": without_lookups(fake.log)}
        if not ok:
            entry["error"] = True
        writes.append(entry)
    return writes


def feature_case(case, features, replies, writing=True):
    """A HID++ 2.0 device with `features`: the settings Solaar builds for it,
    then reads of each, and writes unless `writing` is false."""
    fake = FakeDevice((4, 5), [(FEATURE_SET, 0, 0)] + features, replies)
    device = paired(fake)
    device.online = True
    # When a class's build fails, Solaar 1.1.20 appends the setting before it
    # again: check_feature_settings keeps `setting` from its last pass. The
    # device has it once.
    built = split(list(dict.fromkeys(s for s in device.settings if not excluded(type(s)))))
    vector = {
        "case": case,
        "protocol": "4.5",
        "features": [[f"{fid:04x}", i + 1, flags, version] for i, (fid, flags, version) in enumerate(fake.table[1:])],
        "registers": [],
        "build": without_lookups(fake.log),
    }
    if not device.online:
        # A Logitech error while building: Solaar stops, and the device is offline.
        vector["stopped"] = True
        return vector
    vector["settings"] = [spec_json(s) for s in built]
    vector["reads"], vector["writes"] = exercise(fake, built, writing)
    return vector


#: Solaar's HID++ 1.0 register settings, by name.
REGISTER_SETTINGS = {c.name: c for c in settings_templates.SETTINGS if getattr(c, "register", None) is not None}


def register_case(case, names, registers):
    """A HID++ 1.0 device whose descriptor gives it the register settings
    `names`."""
    fake = FakeDevice((1, 0), registers=registers)
    device = paired(fake)
    device.online = True
    built = [s for s in (REGISTER_SETTINGS[n].build(device) for n in names) if s is not None]
    vector = {
        "case": case,
        "protocol": "1.0",
        "features": [],
        "registers": list(names),
        "build": fake.log,
        "settings": [spec_json(s) for s in built],
    }
    vector["reads"], vector["writes"] = exercise(fake, built)
    return vector


HIRES_SCROLLING, HIRES_WHEEL, LOWRES_WHEEL, THUMB_WHEEL = 0x2120, 0x2121, 0x2130, 0x2150
SMART_SHIFT, SMART_SHIFT_ENHANCED, POINTER_SPEED = 0x2110, 0x2111, 0x2205
FN_INVERSION, NEW_FN_INVERSION, K375S_FN_INVERSION, HOSTS_INFO = 0x40A0, 0x40A2, 0x40A3, 0x1815
CROWN, MR, DUALPLATFORM = 0x4600, 0x8030, 0x4530

#: (case, features, replies): HID++ 2.0 devices with simple settings.
SIMPLE_FEATURES = [
    ("hi-res-scroll", [(HIRES_SCROLLING, 0, 0)], {(HIRES_SCROLLING, 0): b"\x01", (HIRES_SCROLLING, 1): echo}),
    ("an internal feature gives no setting", [(HIRES_SCROLLING, 0x20, 0)], {}),
    ("a hidden feature still does", [(HIRES_SCROLLING, 0x40, 0)], {(HIRES_SCROLLING, 0): b"\x00", (HIRES_SCROLLING, 1): echo}),
    ("lowres-scroll-mode", [(LOWRES_WHEEL, 0, 0)], {(LOWRES_WHEEL, 0): b"\x00", (LOWRES_WHEEL, 1): echo}),
    ("the hires wheel's three bits", [(HIRES_WHEEL, 0, 0)], {(HIRES_WHEEL, 1): b"\x06", (HIRES_WHEEL, 2): echo}),
    ("smart shift: ratcheted", [(SMART_SHIFT, 0, 0)], {(SMART_SHIFT, 0): b"\x02\x0a", (SMART_SHIFT, 1): echo}),
    ("smart shift: freespinning", [(SMART_SHIFT, 0, 0)], {(SMART_SHIFT, 0): b"\x01\x0a", (SMART_SHIFT, 1): echo}),
    ("smart shift: past 50", [(SMART_SHIFT, 0, 0)], {(SMART_SHIFT, 0): b"\x02\xff", (SMART_SHIFT, 1): echo}),
    (
        "smart shift enhanced, with torque",
        [(SMART_SHIFT_ENHANCED, 0, 0)],
        {(SMART_SHIFT_ENHANCED, 0): b"\x01", (SMART_SHIFT_ENHANCED, 1): b"\x02\x0a\x32", (SMART_SHIFT_ENHANCED, 2): echo},
    ),
    (
        "smart shift enhanced, without torque",
        [(SMART_SHIFT_ENHANCED, 0, 0)],
        {(SMART_SHIFT_ENHANCED, 0): b"\x00", (SMART_SHIFT_ENHANCED, 1): b"\x01\x0a\x32", (SMART_SHIFT_ENHANCED, 2): echo},
    ),
    (
        "both smart shifts: the first builds, and torque writes read its ratchet",
        [(SMART_SHIFT, 0, 0), (SMART_SHIFT_ENHANCED, 0, 0)],
        {
            (SMART_SHIFT, 0): b"\x01\x14",
            (SMART_SHIFT, 1): echo,
            (SMART_SHIFT_ENHANCED, 0): b"\x01",
            (SMART_SHIFT_ENHANCED, 1): b"\x02\x0a\x32",
            (SMART_SHIFT_ENHANCED, 2): echo,
        },
    ),
    (
        "a build refused: that setting is skipped",
        [(SMART_SHIFT_ENHANCED, 0, 0)],
        {(SMART_SHIFT_ENHANCED, 0): 0x02, (SMART_SHIFT_ENHANCED, 1): b"\x02\x0a\x32", (SMART_SHIFT_ENHANCED, 2): echo},
    ),
    ("a build with a Logitech error: Solaar stops", [(SMART_SHIFT_ENHANCED, 0, 0)], {(SMART_SHIFT_ENHANCED, 0): 0x05}),
    ("the thumb wheel", [(THUMB_WHEEL, 0, 0)], {(THUMB_WHEEL, 1): b"\x00\x01", (THUMB_WHEEL, 2): echo}),
    ("pointer speed", [(POINTER_SPEED, 0, 0)], {(POINTER_SPEED, 0): b"\x01\x00", (POINTER_SPEED, 1): echo}),
    ("pointer speed: out of range", [(POINTER_SPEED, 0, 0)], {(POINTER_SPEED, 0): b"\x00\x10"}),
    ("fn inversion", [(FN_INVERSION, 0, 0)], {(FN_INVERSION, 0): b"\x01", (FN_INVERSION, 1): echo}),
    ("new fn inversion", [(NEW_FN_INVERSION, 0, 0)], {(NEW_FN_INVERSION, 0): b"\x00", (NEW_FN_INVERSION, 1): echo}),
    (
        "both fn inversions: the first",
        [(FN_INVERSION, 0, 0), (NEW_FN_INVERSION, 0, 0)],
        {(FN_INVERSION, 0): b"\x01", (FN_INVERSION, 1): echo},
    ),
    (
        "K375s fn inversion, on the current host",
        [(K375S_FN_INVERSION, 0, 0), (HOSTS_INFO, 0, 0)],
        {(HOSTS_INFO, 0): b"\x03\x01\x00\x02", (K375S_FN_INVERSION, 0): b"\x02\x01", (K375S_FN_INVERSION, 1): echo},
    ),
    (
        "K375s fn inversion, without hosts info",
        [(K375S_FN_INVERSION, 0, 0)],
        {(K375S_FN_INVERSION, 0): b"\xff\x00", (K375S_FN_INVERSION, 1): echo},
    ),
    ("the crown", [(CROWN, 0, 0)], {(CROWN, 1): b"\x00\x02", (CROWN, 2): echo}),
    ("the MR key's LED", [(MR, 0, 0)], {(MR, 0): echo}),
    ("dual platform", [(DUALPLATFORM, 0, 0)], {(DUALPLATFORM, 0): b"\x01", (DUALPLATFORM, 2): echo}),
    ("dual platform: an unknown platform", [(DUALPLATFORM, 0, 0)], {(DUALPLATFORM, 0): b"\x05"}),
]

#: (case, the descriptor's register settings, replies): HID++ 1.0 devices.
SIMPLE_REGISTERS = [
    (
        "a mouse's registers",
        ["dpi-old", "smooth-scroll", "side-scroll"],
        {(0x81, 0x63, None): b"\x84", (0x81, 0x01, None): b"\x42", (0x80, 0x63, None): b"", (0x80, 0x01, None): b""},
    ),
    (
        "a keyboard's registers",
        ["fn-swap", "hand-detection"],
        {(0x81, 0x09, None): b"\x00\x01", (0x81, 0x01, None): b"\x00\x00\x30", (0x80, 0x09, None): b"", (0x80, 0x01, None): b""},
    ),
    ("a register refused", ["dpi-old"], {(0x81, 0x63, None): INVALID_ADDRESS, (0x80, 0x63, None): INVALID_ADDRESS}),
    ("a register with an unknown choice", ["dpi-old"], {(0x81, 0x63, None): b"\x90"}),
]


def simple():
    vectors = [feature_case(*case) for case in SIMPLE_FEATURES]
    vectors += [register_case(*case) for case in SIMPLE_REGISTERS]
    return vectors


ADJUSTABLE_DPI, EXTENDED_DPI = 0x2201, 0x2202
REPORT_RATE, EXTENDED_REPORT_RATE, ONBOARD_PROFILES = 0x8060, 0x8061, 0x8100

#: 0x8061 keeps a report rate per connection type, and its read asks for one:
#: 0x00 wired, 0x01 wireless. Solaar 1.1.20 reads with no parameter, which
#: gives the wired rate; Famulus asks for the connection in use (m1-logitech,
#: found on the DEX). These devices are all paired behind a receiver.
settings_templates.ExtendedReportRate.rw_options = {"read_fnid": 0x20, "write_fnid": 0x30, "read_prefix": b"\x01"}


def dpi_list(*values, ignore=1):
    """A DPI list reply: `ignore` bytes, then each value; a step is
    0xE000 | step, then the last value."""
    return bytes(ignore) + b"".join(struct.pack("!H", v) for v in values)


def chunks(replies):
    """Replies by the request's last parameter: a chunk index."""
    return lambda params: replies[params[-1]]


def by_direction(replies):
    """Replies by direction (X 0, Y 1) and chunk index."""
    return lambda params: replies[(params[1], params[2])]


def headers(*entries, rom=False):
    """Onboard profile headers: (sector, enabled) each, then the end. Solaar
    reads them 4 bytes at a time, from flash or else from ROM."""
    table = b"".join(struct.pack("!HBB", sector, enabled, 0) for sector, enabled in entries) + b"\xff\xff\x00\x00"
    memory = 0x01 if rom else 0x00

    def reply(params):
        if params[0] != memory:
            return bytes(4)  # empty flash: look in ROM
        offset = params[3]
        return table[offset : offset + 16]

    return reply


def extended_dpi(x, y=0, lod=0):
    """An extended DPI reading: sensor, X and its default, Y and its
    default, lift-off distance."""
    return struct.pack("!BHHHHB", 0, x, x, y, y, lod)


#: (case, features, replies): DPI, report rate and onboard profiles.
PERFORMANCE = [
    (
        "dpi",
        [(ADJUSTABLE_DPI, 0, 0)],
        {
            (ADJUSTABLE_DPI, 1): chunks({0: dpi_list(400, 800, 1600)}),
            (ADJUSTABLE_DPI, 2): struct.pack("!BHH", 0, 800, 800),
            (ADJUSTABLE_DPI, 3): echo,
        },
    ),
    (
        "dpi: a list in two chunks",
        [(ADJUSTABLE_DPI, 0, 0)],
        {
            (ADJUSTABLE_DPI, 1): chunks(
                {
                    0: dpi_list(100, 200, 300, 400, 500, 600, 700) + b"\x03",
                    1: b"\x00\x20" + dpi_list(900, ignore=0),
                }
            ),
            (ADJUSTABLE_DPI, 2): struct.pack("!BHH", 0, 400, 800),
            (ADJUSTABLE_DPI, 3): echo,
        },
    ),
    (
        "dpi: a list with a step, and the default when unset",
        [(ADJUSTABLE_DPI, 0, 0)],
        {
            (ADJUSTABLE_DPI, 1): chunks({0: dpi_list(200, 0xE000 | 200, 1000)}),
            (ADJUSTABLE_DPI, 2): struct.pack("!BHH", 0, 0, 600),
            (ADJUSTABLE_DPI, 3): echo,
        },
    ),
    (
        "extended dpi: X only",
        [(EXTENDED_DPI, 0, 0)],
        {
            (EXTENDED_DPI, 1): b"\x00\x00\x00",
            (EXTENDED_DPI, 2): by_direction({(0, 0): dpi_list(400, 800, 1600, ignore=3)}),
            (EXTENDED_DPI, 5): extended_dpi(800),
            (EXTENDED_DPI, 6): echo,
        },
    ),
    (
        "extended dpi: X, Y and lift-off",
        [(EXTENDED_DPI, 0, 0)],
        {
            (EXTENDED_DPI, 1): b"\x00\x00\x03",
            (EXTENDED_DPI, 2): by_direction(
                {(0, 0): dpi_list(100, 0xE000 | 100, 800, ignore=3), (1, 0): dpi_list(400, 800, ignore=3)}
            ),
            (EXTENDED_DPI, 5): extended_dpi(800, 800, 2),
            (EXTENDED_DPI, 6): echo,
        },
    ),
    (
        "extended dpi: a reading not in the list",
        [(EXTENDED_DPI, 0, 0)],
        {
            (EXTENDED_DPI, 1): b"\x00\x00\x00",
            (EXTENDED_DPI, 2): by_direction({(0, 0): dpi_list(400, 800, ignore=3)}),
            (EXTENDED_DPI, 5): extended_dpi(1200),
        },
    ),
    (
        "report rate",
        [(REPORT_RATE, 0, 0)],
        {(REPORT_RATE, 0): b"\x8b", (REPORT_RATE, 1): b"\x01", (REPORT_RATE, 2): echo},
    ),
    (
        "report rate: every interval",
        [(REPORT_RATE, 0, 0)],
        {(REPORT_RATE, 0): b"\xff", (REPORT_RATE, 1): b"\x07", (REPORT_RATE, 2): echo},
    ),
    ("report rate: no rates", [(REPORT_RATE, 0, 0)], {(REPORT_RATE, 0): b"\x00"}),
    (
        "extended report rate",
        [(EXTENDED_REPORT_RATE, 0, 0)],
        {
            (EXTENDED_REPORT_RATE, 1): b"\x00\x7f",
            (EXTENDED_REPORT_RATE, 2): b"\x04",
            (EXTENDED_REPORT_RATE, 3): echo,
        },
    ),
    (
        "extended report rate: three rates",
        [(EXTENDED_REPORT_RATE, 0, 0)],
        {
            (EXTENDED_REPORT_RATE, 1): b"\x00\x0b",
            (EXTENDED_REPORT_RATE, 2): b"\x00",
            (EXTENDED_REPORT_RATE, 3): echo,
        },
    ),
    (
        "onboard profiles",
        [(ONBOARD_PROFILES, 0, 0)],
        {
            (ONBOARD_PROFILES, 5): headers((0x0001, 1), (0x0002, 1), (0x0003, 0), (0x0101, 1)),
            (ONBOARD_PROFILES, 2): b"\x01",
            (ONBOARD_PROFILES, 4): b"\x00\x02",
            (ONBOARD_PROFILES, 1): echo,
            (ONBOARD_PROFILES, 3): echo,
        },
    ),
    (
        "onboard profiles in ROM, in host mode",
        [(ONBOARD_PROFILES, 0, 0)],
        {
            (ONBOARD_PROFILES, 5): headers((0x0101, 1), (0x0102, 1), rom=True),
            (ONBOARD_PROFILES, 2): b"\x02",
            (ONBOARD_PROFILES, 1): echo,
            (ONBOARD_PROFILES, 3): echo,
        },
    ),
    ("onboard profiles: none enabled", [(ONBOARD_PROFILES, 0, 0)], {(ONBOARD_PROFILES, 5): headers((0x0001, 0))}),
    (
        "the DEX: onboard profiles, extended report rate and extended dpi",
        [(ONBOARD_PROFILES, 0, 0), (EXTENDED_REPORT_RATE, 0, 0), (EXTENDED_DPI, 0, 0)],
        {
            (ONBOARD_PROFILES, 5): headers((0x0001, 1), (0x0002, 1)),
            (ONBOARD_PROFILES, 2): b"\x01",
            (ONBOARD_PROFILES, 4): b"\x00\x01",
            (ONBOARD_PROFILES, 1): echo,
            (ONBOARD_PROFILES, 3): echo,
            (EXTENDED_REPORT_RATE, 1): b"\x00\x7f",
            (EXTENDED_REPORT_RATE, 2): b"\x04",
            (EXTENDED_REPORT_RATE, 3): echo,
            (EXTENDED_DPI, 1): b"\x00\x00\x03",
            (EXTENDED_DPI, 2): by_direction(
                {(0, 0): dpi_list(400, 800, 1600, ignore=3), (1, 0): dpi_list(400, 800, 1600, ignore=3)}
            ),
            (EXTENDED_DPI, 5): extended_dpi(800, 800, 2),
            (EXTENDED_DPI, 6): echo,
        },
    ),
]


def performance():
    return [feature_case(*case) for case in PERFORMANCE]


SIDETONE, EQUALIZER, ADC_MEASUREMENT = 0x8300, 0x8310, 0x1F20


def bands(first, *frequencies):
    """An equalizer's band frequencies from band `first`, 16 bits each."""
    return bytes([first]) + b"".join(struct.pack("!H", f) for f in frequencies)


def gains(*values):
    return struct.pack(f"!{len(values)}b", *values)


#: (case, features, replies): sidetone, equalizer and power management.
AUDIO = [
    ("sidetone", [(SIDETONE, 0, 0)], {(SIDETONE, 0): b"\x3c", (SIDETONE, 1): echo}),
    ("sidetone: past 100", [(SIDETONE, 0, 0)], {(SIDETONE, 0): b"\x80"}),
    (
        "equalizer: ten bands of 12 dB either way",
        [(EQUALIZER, 0, 0)],
        {
            (EQUALIZER, 0): bytes([10, 12, 0, 0, 0]),
            (EQUALIZER, 1): lambda params: {
                0: bands(0, 32, 64, 125, 250, 500, 1000, 2000),
                7: bands(7, 4000, 8000, 16000),
            }[params[0]],
            (EQUALIZER, 2): gains(0, 2, 4, -2, -12, 12, 0, 1, -1, 0),
            (EQUALIZER, 3): echo,
        },
    ),
    (
        "equalizer: a maximum of its own",
        [(EQUALIZER, 0, 0)],
        {
            (EQUALIZER, 0): bytes([5, 6, 0, 0, 3]),
            (EQUALIZER, 1): lambda params: bands(0, 100, 300, 1000, 3000, 10000),
            (EQUALIZER, 2): gains(0, 0, 0, 0, 0),
            (EQUALIZER, 3): echo,
        },
    ),
    (
        "equalizer: a band out of range",
        [(EQUALIZER, 0, 0)],
        {
            (EQUALIZER, 0): bytes([2, 6, 0, 0, 0]),
            (EQUALIZER, 1): lambda params: bands(0, 100, 1000),
            (EQUALIZER, 2): gains(0, 9),
        },
    ),
    (
        "power management",
        [(ADC_MEASUREMENT, 0, 2)],
        {(ADC_MEASUREMENT, 1): b"\x1e", (ADC_MEASUREMENT, 2): echo},
    ),
    ("power management needs version 2", [(ADC_MEASUREMENT, 0, 1)], {}),
]


def audio():
    return [feature_case(*case) for case in AUDIO]


CHANGE_HOST, HOSTS_INFO, MULTIPLATFORM = 0x1814, 0x1815, 0x4531
MKEYS, KEYBOARD_DISABLE_KEYS, HAPTIC = 0x8020, 0x4521, 0x19B0
FORCE_SENSING_BUTTON, ANALOG_BUTTONS = 0x19C0, 0x1B0C


def host_names(current, *hosts):
    """0x1815's replies: each host's (paired, name), 14 bytes of name a read."""

    def info(params):
        paired, name = hosts[params[0]]
        return bytes([params[0], paired, 0, 0, len(name.encode()), 32])

    def name(params):
        text = hosts[params[0]][1].encode()
        return bytes(params[:2]) + text[params[1] : params[1] + 14]

    return {
        (HOSTS_INFO, 0): bytes([0x01, 0, len(hosts), current]),
        (HOSTS_INFO, 1): info,
        (HOSTS_INFO, 3): name,
    }


def platforms(flags, *descriptors):
    """0x4531's replies: whether a platform can be set, the current one, and
    each (platform, OS bits, lowest version, highest version)."""

    def descriptor(params):
        platform, os_bits, low, high = descriptors[params[0]]
        return struct.pack("!BBHHH", platform, 0, os_bits, low, high)

    return lambda current: {
        (MULTIPLATFORM, 0): bytes([flags, 0, len(descriptors), 0, 0, 0, current]),
        (MULTIPLATFORM, 1): descriptor,
        (MULTIPLATFORM, 3): echo,
    }


def force_buttons(*buttons):
    """0x19C0's replies: each (changeable, default, maximum, minimum, current)."""
    return {
        (FORCE_SENSING_BUTTON, 0): bytes([len(buttons)]),
        (FORCE_SENSING_BUTTON, 1): lambda params: struct.pack("!HHHH", *buttons[params[0]][:4]),
        (FORCE_SENSING_BUTTON, 2): lambda params: struct.pack("!H", buttons[params[0]][4]),
        (FORCE_SENSING_BUTTON, 3): echo,
    }


def analog_buttons(count, maxima, *buttons):
    """0x1B0C's replies: the button count and maxima, then each button's
    actuation, rapid trigger (with its flag) and haptics, 2 bits up."""
    actuation, rapid, haptics = maxima

    def current(params):
        a, r, flag, h = buttons[params[0]]
        return bytes([params[0], a << 2, (r << 2) | flag, h << 2])

    return {
        (ANALOG_BUTTONS, 0): bytes([0, count, actuation << 2, rapid << 2, haptics << 2]),
        (ANALOG_BUTTONS, 2): current,
        (ANALOG_BUTTONS, 1): echo,
    }


#: Waveforms 0, 5, 6 and 8: sharp state change, happy and angry alerts, square.
WAVEFORMS = bytes(4) + struct.pack("!I", 0x0161)

#: (case, features, replies): the input settings with code of their own.
INPUT = [
    (
        "change-host: three hosts, no names",
        [(CHANGE_HOST, 0, 0)],
        {(CHANGE_HOST, 0): bytes([3, 1])},
    ),
    (
        "change-host: the device's names, chunked, and this computer's",
        [(CHANGE_HOST, 0, 0), (HOSTS_INFO, 0, 0)],
        {
            (CHANGE_HOST, 0): bytes([3, 1]),
            **host_names(1, (1, "a-laptop-with-a-long-name"), (1, HOST_NAME), (0, "")),
        },
    ),
    ("change-host: one host", [(CHANGE_HOST, 0, 0)], {(CHANGE_HOST, 0): bytes([1, 0])}),
    (
        "multiplatform",
        [(MULTIPLATFORM, 0, 0)],
        platforms(0x02, (0, 0x0500, 0, 0), (1, 0x2000, 0x0A04, 0x0B00), (2, 0x4000, 0, 0))(1),
    ),
    (
        "multiplatform: a platform already named",
        [(MULTIPLATFORM, 0, 0)],
        platforms(0x02, (0, 0x0400, 0, 0), (1, 0x0400, 0, 0), (2, 0x0100, 0x0600, 0x0A00))(2),
    ),
    ("multiplatform: can't be set", [(MULTIPLATFORM, 0, 0)], platforms(0x01, (0, 0x0400, 0, 0))(0)),
    ("m-key leds", [(MKEYS, 0, 0)], {(MKEYS, 0): b"\x03", (MKEYS, 1): echo}),
    (
        "disable keys",
        [(KEYBOARD_DISABLE_KEYS, 0, 0)],
        {
            (KEYBOARD_DISABLE_KEYS, 0): b"\x1b",
            (KEYBOARD_DISABLE_KEYS, 1): b"\x02",
            (KEYBOARD_DISABLE_KEYS, 2): echo,
        },
    ),
    (
        "haptics: four levels, and waveforms",
        [(HAPTIC, 0, 0)],
        {(HAPTIC, 0): WAVEFORMS, (HAPTIC, 1): bytes([0x01, 50, 0x01]), (HAPTIC, 2): echo, (HAPTIC, 4): echo},
    ),
    (
        "haptics: any level, and one waveform",
        [(HAPTIC, 0, 0)],
        {(HAPTIC, 0): bytes(4) + struct.pack("!I", 1), (HAPTIC, 1): bytes([0x01, 40, 0x00]), (HAPTIC, 2): echo},
    ),
    (
        "haptics: off",
        [(HAPTIC, 0, 0)],
        {(HAPTIC, 0): WAVEFORMS, (HAPTIC, 1): bytes([0x00, 30, 0x00]), (HAPTIC, 2): echo, (HAPTIC, 4): echo},
    ),
    ("force sensing: one button", [(FORCE_SENSING_BUTTON, 0, 0)], force_buttons((1, 0x100, 0x200, 0x80, 0x150))),
    (
        "force sensing: two buttons",
        [(FORCE_SENSING_BUTTON, 0, 0)],
        force_buttons((1, 0x100, 0x200, 0x80, 0x100), (0, 0x120, 0x300, 0x40, 0x2F0)),
    ),
    (
        "analog buttons: two of three",
        [(ANALOG_BUTTONS, 0, 0)],
        analog_buttons(3, (10, 5, 5), (5, 3, 1, 2), (7, 2, 0, 0)),
    ),
    ("analog buttons: none", [(ANALOG_BUTTONS, 0, 0)], analog_buttons(0, (10, 5, 5))),
]


def input_settings():
    return [feature_case(*case) for case in INPUT]


REPROG_CONTROLS_V4, PERSISTENT_REMAPPABLE_ACTION = 0x1B04, 0x1C00
LEFT, RIGHT, MIDDLE, BACK, FORWARD = 0x0050, 0x0051, 0x0052, 0x0053, 0x0056


def reprog_keys(keys, mapped, failing=()):
    """0x1B04's replies: each key's (control, task, group, group mask), what
    the controls are mapped to (0: itself), and those whose reporting fails."""

    def info(params):
        cid, task, group, gmask = keys[params[0]]
        return struct.pack("!HHBBBBB", cid, task, 0x30, 0, group, gmask, 0)

    def reporting(params):
        cid = struct.unpack("!H", params[:2])[0]
        if cid in failing:
            return INVALID_ARGUMENT
        return struct.pack("!HBHB", cid, 0, mapped.get(cid, 0), 0)

    return {
        (REPROG_CONTROLS_V4, 0): bytes([len(keys)]),
        (REPROG_CONTROLS_V4, 1): info,
        (REPROG_CONTROLS_V4, 2): reporting,
        (REPROG_CONTROLS_V4, 3): echo,
    }


#: Left and right in group 1, unmappable; the middle in group 2, mappable to
#: groups 1 and 2; back and forward in group 2, mappable within it.
MOUSE_KEYS = [
    (LEFT, 0x0038, 1, 0x00),
    (RIGHT, 0x0039, 1, 0x00),
    (MIDDLE, 0x003A, 2, 0x03),
    (BACK, 0x003C, 2, 0x02),
    (FORWARD, 0x003E, 2, 0x02),
]


def remap_keys(capabilities, keys):
    """0x1C00's replies: its capabilities, and each key's control and action
    (action type, code, modifiers)."""

    def control(params):
        return struct.pack("!H", keys[params[0]][0])

    def mapping(params):
        cid = struct.unpack("!H", params[:2])[0]
        action, code, mods = next(k[1] for k in keys if k[0] == cid)
        return struct.pack("!HBBHBB", cid, 0xFF, action, code, mods, 1)

    return {
        (PERSISTENT_REMAPPABLE_ACTION, 0): struct.pack("!H", capabilities),
        (PERSISTENT_REMAPPABLE_ACTION, 1): bytes([len(keys)]),
        (PERSISTENT_REMAPPABLE_ACTION, 2): control,
        (PERSISTENT_REMAPPABLE_ACTION, 3): mapping,
        (PERSISTENT_REMAPPABLE_ACTION, 4): echo,
        (PERSISTENT_REMAPPABLE_ACTION, 5): echo,
    }


#: (case, features, replies): reprogrammable and persistent remappable keys.
KEYS = [
    (
        "reprogrammable keys",
        [(REPROG_CONTROLS_V4, 0, 0)],
        # The middle as itself, back as forward; forward's reporting fails.
        reprog_keys(MOUSE_KEYS, {BACK: FORWARD}, failing={FORWARD}),
    ),
    (
        "reprogrammable keys: none can be mapped",
        [(REPROG_CONTROLS_V4, 0, 0)],
        reprog_keys(MOUSE_KEYS[:2], {}),
    ),
    (
        "reprogrammable keys: mapped to a control it can't be",
        [(REPROG_CONTROLS_V4, 0, 0)],
        reprog_keys(MOUSE_KEYS, {BACK: LEFT}),
    ),
    (
        "persistent remappable keys: keys and consumer codes",
        [(PERSISTENT_REMAPPABLE_ACTION, 0, 0)],
        # Cntrl+A, volume up, nothing, and a mouse button it can't offer.
        remap_keys(0x0041, [(LEFT, (1, 0x04, 0x01)), (RIGHT, (7, 0xE9, 0)), (MIDDLE, (0, 0x55, 3)), (BACK, (2, 0x08, 0))]),
    ),
    (
        "persistent remappable keys: keys, mouse buttons and horizontal scroll",
        [(PERSISTENT_REMAPPABLE_ACTION, 0, 0)],
        remap_keys(0x0023, [(BACK, (2, 0x08, 0)), (FORWARD, (6, 0x4000, 0))]),
    ),
    (
        "persistent remappable keys: a key code Solaar can't name",
        [(PERSISTENT_REMAPPABLE_ACTION, 0, 0)],
        remap_keys(0x0041, [(LEFT, (1, 0x03, 0))]),
    ),
    (
        "persistent remappable keys: actions it can't offer",
        [(PERSISTENT_REMAPPABLE_ACTION, 0, 0)],
        remap_keys(0x0001, [(LEFT, (1, 0x04, 0))]),
    ),
]


def keys():
    return [feature_case(*case) for case in KEYS]


GESTURE_2 = 0x6501

#: Solaar caches a device's gestures only once reading them succeeds, so it
#: reads them again for each gesture class when the read fails. Famulus
#: reads them once (the spec says so): here a failed read is kept, as the
#: empty gestures of a device without the feature.
SOLAAR_GESTURES = solaar_device.Device.gestures.fget


def gestures_once(self):
    if self._gestures is None:
        try:
            return SOLAAR_GESTURES(self)
        except Exception:
            self._gestures = ()
            raise
    return self._gestures


solaar_device.Device.gestures = property(gestures_once)


def gesture_fields(fields, enabled=(), params=None):
    """0x6501's replies: its fields, as (high, low), eight a request and then
    the end; which gestures are enabled, by their index; and each
    parameter's value, by its index."""
    fields = list(fields) + [(0x01, 0x00)]
    params = params or {}

    def chunk(request):
        start = (request[0] << 8) | request[1]
        return b"".join(bytes(f) for f in fields[start : start + 8]).ljust(16, b"\x00")

    def enabled_bits(request):
        offset, mask = request[0], request[2]
        return bytes([sum(1 << (i % 8) for i in enabled if i // 8 == offset) & mask])

    return {
        (GESTURE_2, 0): chunk,
        (GESTURE_2, 1): enabled_bits,
        (GESTURE_2, 2): echo,
        (GESTURE_2, 7): lambda request: params[request[0]],
        (GESTURE_2, 8): echo,
    }


#: Gesture fields' high bytes: a gesture that can be enabled (and diverted,
#: and shown), one that can only be diverted, and one enabled by default.
ENABLE, ENABLE_DIVERT, ENABLE_DIVERT_SHOW, DIVERT, BY_DEFAULT = 0x81, 0x83, 0x87, 0x82, 0xA0
#: A spec, a parameter of 2 and of 4 bytes, a grouping, and a field Solaar
#: doesn't know.
SPEC, PARAM_2, PARAM_4, GROUPING, UNKNOWN_FIELD = 0x41, 0x22, 0x24, 0x04, 0x05
EXTRA_CAPABILITIES, PIXEL_ZONE, RATIO_ZONE, SCALE_FACTOR = 1, 2, 3, 4

#: (case, features, replies[, writing]): gestures and their parameters.
GESTURES = [
    (
        "gestures and their parameters",
        [(GESTURE_2, 0, 0)],
        gesture_fields(
            [
                # Two taps, out of order; a gesture that can't be enabled;
                # one enabled by default, without a label.
                (ENABLE_DIVERT, 2),
                (ENABLE_DIVERT_SHOW, 1),
                (DIVERT, 3),
                (BY_DEFAULT, 4),
                (SPEC, 1),
                (0x31, EXTRA_CAPABILITIES),
                (ENABLE, 10),
                (ENABLE, 11),
                # The second request: four more gestures, the last at index 8,
                # in the second byte of enable bits.
                (ENABLE, 12),
                (ENABLE, 20),
                (ENABLE, 21),
                (ENABLE, 45),
                (GROUPING, 0x00),
                (PARAM_2, SCALE_FACTOR),
                (PARAM_4, RATIO_ZONE),
                (UNKNOWN_FIELD, 0x00),
            ],
            enabled={1, 2, 6, 8},
            params={1: struct.pack("!H", 0x0100), 2: bytes([10, 20, 200, 100])},
        ),
    ),
    (
        "gestures: none can be enabled",
        [(GESTURE_2, 0, 0)],
        gesture_fields(
            [(DIVERT, 1), (PARAM_4, PIXEL_ZONE)],
            params={0: struct.pack("!HHHH", 0, 0, 0x0400, 0x0300)},
        ),
    ),
    (
        "gestures: one Solaar doesn't know",
        [(GESTURE_2, 0, 0)],
        gesture_fields([(ENABLE, 1), (ENABLE, 7)]),
    ),
    (
        "gestures: a parameter Solaar doesn't know",
        [(GESTURE_2, 0, 0)],
        gesture_fields([(ENABLE, 1), (PARAM_2, 5)]),
    ),
    (
        "gestures: every one Solaar knows, by label",
        [(GESTURE_2, 0, 0)],
        gesture_fields([(ENABLE, int(g)) for g in hidpp20.GestureId], enabled=range(0, 60, 3)),
        False,
    ),
]


def gestures():
    return [feature_case(*case) for case in GESTURES]


BACKLIGHT2, BACKLIGHT3, BRIGHTNESS_CONTROL = 0x1982, 0x1983, 0x8040


def backlight(enabled, mode, supported, level, levels, durations, low_bits=0x05):
    """0x1982's replies: its state (enabled, options with the mode in bits
    3 and 4, what it supports, its effects, level and three delays in
    5-second units), and how many levels it has."""
    dho, dhi, dpow = durations
    state = struct.pack("<BBBHBHHH", enabled, (mode << 3) | low_bits, supported, 0x0003, level, dho, dhi, dpow)
    return {
        (BACKLIGHT2, 0): state,
        (BACKLIGHT2, 1): echo,
        (BACKLIGHT2, 2): bytes([levels]),
    }


#: Backlight2's support bits.
AUTO, TEMPORARY, PERMANENT = 0x08, 0x10, 0x20


def brightness(maximum, steps, caps, minimum, on, value):
    """0x8040's replies: its range, steps and capabilities, whether it's on,
    and its brightness."""
    return {
        (BRIGHTNESS_CONTROL, 0): struct.pack("!HBBH", maximum, steps, caps, minimum),
        (BRIGHTNESS_CONTROL, 1): struct.pack("!H", value),
        (BRIGHTNESS_CONTROL, 2): echo,
        (BRIGHTNESS_CONTROL, 3): bytes([on]),
        (BRIGHTNESS_CONTROL, 4): echo,
    }


#: Brightness Control's capability: it can be switched off and on.
ON_OFF_CAPABLE = 0x04

#: (case, features, replies): backlights and brightness.
LIGHTING = [
    (
        "a keyboard backlight: automatic and manual, its level and delays",
        [(BACKLIGHT2, 0, 3)],
        backlight(1, 3, AUTO | PERMANENT, 4, 8, (6, 12, 24)),
    ),
    (
        "a keyboard backlight, version 2: on or off",
        [(BACKLIGHT2, 0, 2)],
        backlight(0, 0, 0, 0, 8, (6, 12, 24)),
    ),
    (
        "a keyboard backlight: one level, delays out of range, and a mode it can't offer",
        [(BACKLIGHT2, 0, 3)],
        backlight(1, 2, AUTO | TEMPORARY, 0, 1, (0, 200, 120)),
    ),
    (
        "a keyboard's timed backlight",
        [(BACKLIGHT3, 0, 0)],
        {(BACKLIGHT3, 1): struct.pack("!H", 300), (BACKLIGHT3, 2): echo},
    ),
    (
        "brightness: on and off, in halving steps",
        [(BRIGHTNESS_CONTROL, 0, 0)],
        brightness(100, 5, ON_OFF_CAPABLE, 10, 1, 55),
    ),
    (
        "brightness: off",
        [(BRIGHTNESS_CONTROL, 0, 0)],
        brightness(100, 5, ON_OFF_CAPABLE, 10, 0, 55),
    ),
    (
        "brightness: in halving steps, always on",
        [(BRIGHTNESS_CONTROL, 0, 0)],
        brightness(100, 5, 0, 10, 1, 30),
    ),
    (
        "brightness: no steps",
        [(BRIGHTNESS_CONTROL, 0, 0)],
        brightness(200, 0, 0, 10, 1, 120),
    ),
]


def lighting():
    return [feature_case(*case) for case in LIGHTING]


COLOR_LED_EFFECTS = 0x8070
#: LED effect IDs.
DISABLED_EFFECT, STATIC, CYCLE, BREATHE, RIPPLE = 0x00, 0x01, 0x03, 0x0A, 0x0B
#: An effect ID Solaar doesn't know.
UNKNOWN_EFFECT = 0x05
#: Zone locations.
PRIMARY, LOGO = 0x0001, 0x0002


def led_zones(capabilities, zones, current=None, control=1):
    """0x8070's replies: its capabilities (bit 0: zones report their
    effect); its zones, each a location and its effects as (the device's
    index for it, effect ID); each zone's current effect, as the bytes it
    reports; and LED control's state."""
    current = current or {}

    def zone_info(request):
        location, effects = zones[request[0]]
        return struct.pack("!BHB", request[0], location, len(effects))

    def effect_info(request):
        index, effect = zones[request[0]][1][request[1]]
        return struct.pack("!BBHHH", request[0], index, effect, 0x0000, 0x0000)

    return {
        (COLOR_LED_EFFECTS, 0): struct.pack("!BHH", len(zones), 0x0000, capabilities),
        (COLOR_LED_EFFECTS, 1): zone_info,
        (COLOR_LED_EFFECTS, 2): effect_info,
        (COLOR_LED_EFFECTS, 3): echo,
        (COLOR_LED_EFFECTS, 7): bytes([control]),
        (COLOR_LED_EFFECTS, 8): echo,
        (COLOR_LED_EFFECTS, 14): lambda request: current[request[0]],
    }


#: (case, features, replies): LED control and zone effects.
ZONES = [
    (
        "LED zones: primary and logo, each reporting its effect",
        [(COLOR_LED_EFFECTS, 0, 0)],
        led_zones(
            0x0001,
            [
                (PRIMARY, [(0, DISABLED_EFFECT), (1, STATIC), (2, BREATHE)]),
                # The device's own indexes, and an effect Solaar doesn't know.
                (LOGO, [(0x10, STATIC), (0x11, CYCLE), (0x12, UNKNOWN_EFFECT), (0x13, RIPPLE)]),
            ],
            current={
                # Breathe: red, a 3000 ms period, a sine wave, at 100.
                0: bytes([2, 0xFF, 0x00, 0x00, 0x0B, 0xB8, 0x01, 0x64]),
                # Cycle: a 5000 ms period, at 50.
                1: bytes([0x11, 0, 0, 0, 0, 0, 0x13, 0x88, 0x32]),
            },
        ),
    ),
    (
        "LED zones: ones that can't report their effect, at a location Solaar doesn't name and its unknown one",
        [(COLOR_LED_EFFECTS, 0, 0)],
        led_zones(0x0000, [(0x0020, [(0, STATIC)]), (0x0000, [(0, DISABLED_EFFECT)])], control=0),
    ),
    (
        "LED zones: reporting an effect Solaar doesn't know",
        [(COLOR_LED_EFFECTS, 0, 0)],
        led_zones(0x0001, [(PRIMARY, [(0, STATIC), (1, UNKNOWN_EFFECT)])], current={0: bytes([1])}),
    ),
]


def zones():
    return [feature_case(*case) for case in ZONES]


# Receivers

#: What every receiver below answers alike: the configuration-pending,
#: notification-flags and connected-devices writes.
RECEIVER_WRITES = {
    (0x80, 0x03, 0xFF): b"",
    (0x80, 0x00, 0x00): b"",
    (0x80, 0x02, 0x02): b"",
}


def connected(count):
    """The connection register's reply: the number of paired devices."""
    return {(0x81, 0x02, None): bytes([0x00, count, 0x00])}


def notification_flags(flags):
    return {(0x81, 0x00, None): flags.to_bytes(3, "big") if isinstance(flags, int) and flags >= 0x100 else flags}


def receiver_info(max_devices):
    """Register 0x2B5 sub-register 0x03: a serial (zeroed), then the maximum
    number of devices at byte 6."""
    return {(0x83, 0xB5, 0x03): bytes([0x03, 0, 0, 0, 0, 0x00, max_devices])}


def pairing(slot, wpid, kind, polling=0x08):
    """Unifying-style pairing information for `slot`: wpid at bytes 3-4,
    the kind in byte 7's low nibble."""
    return {(0x83, 0xB5, 0x20 + slot - 1): bytes([0x20 + slot - 1, 0x00, polling]) + bytes.fromhex(wpid) + bytes([0, 0, kind])}


def extended_pairing(slot, switch=0x01):
    """Extended pairing information: a serial (zeroed) and the power switch."""
    return {(0x83, 0xB5, 0x30 + slot - 1): bytes([0x30 + slot - 1, 0, 0, 0, 0, 0, 0, 0, 0, switch])}


def codename(slot, name):
    encoded = name.encode("ascii")
    return {(0x83, 0xB5, 0x40 + slot - 1): bytes([0x40 + slot - 1, len(encoded)]) + encoded}


def bolt_pairing(slot, wpid, kind):
    """Bolt pairing information: the kind, then the wpid low byte first, then
    a serial (zeroed)."""
    w = bytes.fromhex(wpid)
    return {(0x83, 0xB5, 0x50 + slot): bytes([0x50 + slot, kind, w[1], w[0], 0, 0, 0, 0])}


def bolt_codename(slot, name, length=None):
    encoded = name.encode("ascii")
    size = len(encoded) if length is None else length
    return {(0x83, 0xB5, 0x60 + slot): bytes([0x60 + slot, 0x01, size]) + encoded}


MOUSE, KEYBOARD = 0x02, 0x01

RECEIVER_CASES = [
    (
        "lightspeed: one slot, a device with no descriptor and no codename",
        0xC54D,
        {
            **receiver_info(1),
            **notification_flags(0x000900),
            **connected(1),
            **pairing(1, "40B8", MOUSE),
            **extended_pairing(1),
            (0x83, 0xB5, 0x40): INVALID_ADDRESS,
        },
    ),
    (
        "unifying: an empty slot between two devices, a missing serial",
        0xC52B,
        {
            **receiver_info(6),
            **notification_flags(0x000900),
            **connected(2),
            **pairing(1, "4082", MOUSE),
            **extended_pairing(1),
            (0x83, 0xB5, 0x21): UNKNOWN_DEVICE,
            **pairing(3, "2B0A", KEYBOARD),
            (0x83, 0xB5, 0x32): INVALID_ADDRESS,
            (0x83, 0xD5, None): INVALID_ADDRESS,
            **codename(3, "K999"),
        },
    ),
    (
        "unifying: a maximum out of range, no devices",
        0xC532,
        {
            **receiver_info(9),
            **notification_flags(0x000100),
            **connected(0),
        },
    ),
    (
        "nano: no receiver information, no flags, the undocumented registers",
        0xC534,
        {
            (0x83, 0xB5, 0x03): INVALID_ADDRESS,
            (0x81, 0x00, None): INVALID_ADDRESS,
            **connected(1),
            (0x83, 0xB5, 0x20): INVALID_ADDRESS,
            (0x83, 0xB5, 0x04): bytes([0x04, 0x00, 0x00, 0x40, 0x38]),
            (0x83, 0xB5, 0x30): INVALID_ADDRESS,
            (0x83, 0xD5, None): bytes([0x00, 0, 0, 0, 0]),
        },
    ),
    (
        # Solaar looks in every slot for the device the count promises.
        "nano: neither pairing register, in any slot",
        0xC52F,
        {
            **receiver_info(1),
            **notification_flags(0x000900),
            **connected(1),
            **{(0x83, 0xB5, 0x20 + i): INVALID_ADDRESS for i in range(7)},
            (0x83, 0xB5, 0x04): INVALID_ADDRESS,
        },
    ),
    (
        "bolt: an empty slot, then a device with a codename",
        0xC548,
        {
            (0x83, 0xFB, None): bytes(16),
            **notification_flags(0x000900),
            **connected(1),
            (0x83, 0xB5, 0x51): UNKNOWN_DEVICE,
            **bolt_pairing(2, "B35B", KEYBOARD),
            **bolt_codename(2, "MX Keys S", length=20),
        },
    ),
    (
        "27 MHz: no pairing registers",
        0xC517,
        {
            **notification_flags(0x000900),
            **connected(2),
        },
    ),
]


def solaar_receiver_for(product, registers):
    """Solaar's receiver class for `product`, over a fake endpoint."""
    info = base_usb.KNOWN_RECEIVERS[product]
    fake = FakeDevice(registers={**RECEIVER_WRITES, **registers})
    low = FakeLowLevel({0xFF: fake})
    rclass = solaar_receiver.receiver_class_mapping.get(info["receiver_kind"], solaar_receiver.Receiver)
    return fake, low, rclass(low, info["receiver_kind"], info, 1, "/dev/fake-receiver", product)


def wpid_text(wpid):
    return wpid.lower() if wpid else None


def receivers():
    vectors = []
    for case, product, registers in RECEIVER_CASES:
        info = base_usb.KNOWN_RECEIVERS[product]
        try:
            fake, _low, receiver = solaar_receiver_for(product, registers)
            # Solaar's listener: notifications on, then the paired devices,
            # then the connected-devices trigger.
            flags = receiver.enable_connection_notifications()
            devices = list(receiver)
            receiver.notify_devices()
        except Script as e:
            raise Script(f"{case}: {e}") from e
        vectors.append(
            {
                "case": case,
                "family": info["receiver_kind"].lower(),
                "usb": f"{info['vendor_id']:04x}:{product:04x}",
                "product_max_devices": info.get("max_devices"),
                "described": sorted(wpid_text(d.wpid) for d in devices if descriptors.get_wpid(d.wpid)),
                "exchanges": fake.log,
                "max_devices": receiver.max_devices,
                "flags": int(flags) if flags is not None else None,
                "paired": [
                    [
                        d.number,
                        wpid_text(d.wpid),
                        str(d._kind) if d._kind is not None else None,
                        # Read from the receiver only for a wpid with no descriptor.
                        None if descriptors.get_wpid(d.wpid) else d._codename,
                    ]
                    for d in devices
                ],
            }
        )
    return vectors


RECEIVER_FIRMWARE_CASES = [
    (
        "firmware, build, bootloader and another layer",
        {
            (0x81, 0xF1, 0x01): bytes([0x01, 0x12, 0x09]),
            (0x81, 0xF1, 0x02): bytes([0x02, 0x00, 0x1F]),
            (0x81, 0xF1, 0x04): bytes([0x04, 0x02, 0x03]),
            (0x81, 0xF1, 0x03): bytes([0x03, 0x01, 0x07]),
        },
    ),
    (
        "no build, no bootloader",
        {
            (0x81, 0xF1, 0x01): bytes([0x01, 0x39, 0x04]),
            (0x81, 0xF1, 0x02): INVALID_ADDRESS,
            (0x81, 0xF1, 0x04): INVALID_ADDRESS,
            (0x81, 0xF1, 0x03): bytes([0x03, 0x00, 0x00]),
        },
    ),
    ("no firmware register", {(0x81, 0xF1, 0x01): INVALID_ADDRESS}),
]


def receiver_firmware():
    """HID++ 1.0 firmware, from register 0xF1: what Solaar shows for a receiver."""
    vectors = []
    for case, registers in RECEIVER_FIRMWARE_CASES:
        fake, _low, receiver = solaar_receiver_for(0xC54D, {**receiver_info(1), **registers})
        fake.log.clear()
        firmware = hidpp10.Hidpp10().get_firmware(receiver)
        vectors.append(
            {
                "case": case,
                "exchanges": fake.log,
                "firmware": [firmware_json(f) for f in firmware] if firmware else [],
            }
        )
    return vectors


# Connection notifications

LIGHTSPEED_DEX = (0xC54D, 1, "40B8", MOUSE)

CONNECTION_CASES = [
    ("link up", LIGHTSPEED_DEX, "100141 0c 02b840"),
    ("link down", LIGHTSPEED_DEX, "100141 0c 42b840"),
    ("link up, encrypted, with a payload", LIGHTSPEED_DEX, "100141 0c a2b840"),
    ("a connection with no protocol", LIGHTSPEED_DEX, "100141 00 02b840"),
    ("powered on", LIGHTSPEED_DEX, "10014b 01 000000"),
    ("a power notification that isn't powered on", LIGHTSPEED_DEX, "10014b 02 000000"),
    ("raw input", LIGHTSPEED_DEX, "100149 03 000000"),
    ("a disconnection of an unknown type", LIGHTSPEED_DEX, "100140 01 000000"),
    ("unpaired, from a receiver that doesn't re-pair", LIGHTSPEED_DEX, "100140 02 000000"),
    ("unpaired, from a receiver that re-pairs", (0xC534, 1, "4038", MOUSE), "100140 02 000000"),
    ("unpaired, from a Bolt receiver", (0xC548, 2, "B35B", KEYBOARD), "100240 02 000000"),
    ("DJ: connected", LIGHTSPEED_DEX, "200142 00" + "00" * 11),
    ("DJ: link lost", LIGHTSPEED_DEX, "200142 01" + "00" * 11),
    ("DJ: paired", LIGHTSPEED_DEX, "200141 00" + "00" * 11),
    ("DJ: unpaired", LIGHTSPEED_DEX, "200140 00" + "00" * 11),
    ("DJ: a mouse report", LIGHTSPEED_DEX, "200102 00" + "00" * 11),
    ("27 MHz: connected", (0xC517, 1, "0022", MOUSE), "100141 02 000022"),
    ("27 MHz: a keyboard, encrypted", (0xC517, 3, "0041", KEYBOARD), "100341 02 800041"),
    ("a reply, not a notification", LIGHTSPEED_DEX, "10ff8102 000900"),
]


def connections():
    vectors = []
    for case, (product, slot, wpid, kind), report in CONNECTION_CASES:
        report = bytes.fromhex(report.replace(" ", ""))
        info = base_usb.KNOWN_RECEIVERS[product]
        fake, low, receiver = solaar_receiver_for(
            product,
            {
                **receiver_info(6),
                (0x83, 0xFB, None): bytes(16),
                # Asked for a device with no descriptor, before the log starts.
                (0x83, 0xB5, 0x40 + slot - 1): INVALID_ADDRESS,
                (0x83, 0xB5, 0x60 + slot): INVALID_ADDRESS,
            },
        )
        pairing_info = {
            "wpid": wpid,
            "kind": hidpp10_constants.DEVICE_KIND[kind],
            "serial": None,
            "polling": None,
            "power_switch": None,
        }
        device = solaar_device.Device(low, receiver, slot, True, pairing_info=pairing_info)
        receiver._devices[slot] = device
        changes = []
        device.changed = lambda active=None, alert=None, reason=None, push=False: changes.append(active)
        fake.log.clear()

        event = None
        notification = base.make_notification(report[0], report[1], report[2:])
        # Solaar's listener ignores DJ pairing notifications before processing.
        if notification is not None and not (notification.sub_id == 0x41 and notification.report_id == base.DJ_MESSAGE_ID):
            paired = None
            if notification.sub_id == 0x41 and notification.report_id != base.DJ_MESSAGE_ID and notification.address:
                _online, _encrypted, nwpid, nkind = receiver.notification_information(slot, notification)
                paired = [wpid_text(nwpid), str(nkind) if nkind is not None else None]
            solaar_notifications.process(device, notification)
            if device.wpid is None:
                event = {"slot": slot, "link": "unpaired"}
            elif changes and changes[-1] is not None:
                event = {"slot": slot, "link": "up" if changes[-1] else "down"}
                if paired:
                    event["wpid"], event["kind"] = paired
        vectors.append(
            {
                "case": case,
                "family": info["receiver_kind"].lower(),
                "report": report.hex(),
                "exchanges": fake.log,
                "event": event,
            }
        )
    return vectors


# Changes made on the device

#: A device with every feature whose notifications Solaar takes as changes
#: made on the device, after the feature set.
CHANGE_FEATURES = [(ONBOARD_PROFILES, 0, 0), (BACKLIGHT2, 0, 0), (HIRES_WHEEL, 0, 0), (BRIGHTNESS_CONTROL, 0, 0)]


def change_event(feature, address, data):
    """A long report from slot 1: the feature's index, then the address."""
    index = 2 + [f for f, _flags, _version in CHANGE_FEATURES].index(feature)
    return bytes([0x11, 0x01, index, address]) + bytes(data).ljust(16, b"\0")


#: Onboard profiles' DPI button (address 0x10) isn't here: Solaar reads the
#: active profile to find the DPI it now has, which Famulus doesn't
#: (m1-logitech, "Changes made on the device").
SETTING_EVENTS = [
    ("0x8100: a profile switch", change_event(ONBOARD_PROFILES, 0x00, b"\x00\x02")),
    ("0x8100: a read-only profile", change_event(ONBOARD_PROFILES, 0x00, b"\x01\x01")),
    ("0x8100: no profile", change_event(ONBOARD_PROFILES, 0x00, b"\x00\x00")),
    ("0x8100: another function", change_event(ONBOARD_PROFILES, 0x20, b"\x00\x02")),
    ("0x1982: a backlight level", change_event(BACKLIGHT2, 0x00, b"\x01\x03")),
    ("0x1982: another function", change_event(BACKLIGHT2, 0x10, b"\x01\x03")),
    ("0x2121: ratcheted", change_event(HIRES_WHEEL, 0x10, b"\x01")),
    ("0x2121: freespinning", change_event(HIRES_WHEEL, 0x10, b"\x00")),
    ("0x2121: an unusual ratchet", change_event(HIRES_WHEEL, 0x10, b"\x02")),
    ("0x2121: the wheel turning", change_event(HIRES_WHEEL, 0x00, b"\x11\x00\x05")),
    ("0x8040: a brightness", change_event(BRIGHTNESS_CONTROL, 0x00, b"\x00\x80")),
    ("0x8040: switched off", change_event(BRIGHTNESS_CONTROL, 0x10, b"\x00")),
    ("0x8040: switched on", change_event(BRIGHTNESS_CONTROL, 0x10, b"\x01")),
    ("0x8040: another function", change_event(BRIGHTNESS_CONTROL, 0x20, b"\x01")),
]


class NoProfiles:
    """Onboard profiles with nothing read from them. On a switch Solaar
    reads the profiles from the device's memory, for the DPI and report rate
    the new one holds. Famulus doesn't read them, so Solaar is given none."""

    profiles = {}


def setting_events():
    vectors = []
    for case, report in SETTING_EVENTS:
        fake = FakeDevice((4, 5), [(FEATURE_SET, 0, 0)] + CHANGE_FEATURES, {(BRIGHTNESS_CONTROL, 1): b"\x00\x60"})
        device = paired(fake)
        device.protocol  # pinged now, not while processing
        device._profiles = NoProfiles()
        device.changed = lambda active=None, alert=None, reason=None, push=False: None
        changes = []
        device.setting_callback = lambda _device, sclass, values: changes.append([sclass.name, *values])
        notification = base.make_notification(report[0], report[1], report[2:])
        solaar_notifications.process(device, notification)
        if len(changes) > 1:
            raise Script(f"{case}: more than one change: {changes}")
        vectors.append(
            {
                "case": case,
                "features": [[f"{fid:04x}", i + 1, flags, version] for i, (fid, flags, version) in enumerate(fake.table[1:])],
                "report": report.hex(),
                "exchanges": without_lookups(fake.log),
                "changed": changes[0] if changes else None,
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
        "battery": battery(),
        "battery_events": battery_events(),
        "setting_events": setting_events(),
        "classes": classes(),
        "simple": simple(),
        "performance": performance(),
        "audio": audio(),
        "host_name": HOST_NAME,
        "input": input_settings(),
        "keys": keys(),
        "gestures": gestures(),
        "lighting": lighting(),
        "zones": zones(),
        "choice_tables": TABLES,
        "receivers": receivers(),
        "receiver_firmware": receiver_firmware(),
        "connections": connections(),
    }
    OUT.write_text(json.dumps(golden, indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"solaar golden: wrote {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
