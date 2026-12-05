# SPDX-License-Identifier: GPL-3.0-or-later
"""A Logitech device probed while switched off must recover once it's switched on."""

import unittest
from types import SimpleNamespace

from famulus.backends.logitech import LogitechDevice


class FakeSolaarDevice:
    """Answers ping; battery works only if `alive`."""

    def __init__(self, alive):
        self.alive = alive
        self.name, self.codename, self.kind = "PRO X Wireless Gaming Headset", "PRO Headset", "headset"
        self.wpid, self.serial, self.number, self.receiver = "0ABA", "FFFFFFFF", 255, None
        self.settings = []
        self.closed = False

    def ping(self):
        return True  # the dongle answers even with the headset off

    def battery(self):
        if not self.alive:
            raise RuntimeError("feature request failed")
        return SimpleNamespace(level=42, status=SimpleNamespace(name="DISCHARGING"), voltage=3784)

    def close(self):
        self.closed = True


class RecoveryTest(unittest.TestCase):
    def test_off_then_on(self):
        devices = [FakeSolaarDevice(alive=False)]

        def factory():
            devices.append(FakeSolaarDevice(alive=True))
            return devices[-1]

        d = LogitechDevice(devices[0], factory=factory)
        self.assertFalse(d.online, "ping alone must not count as online")
        self.assertIsNone(d.battery())

        d.refresh()  # headset switched on meanwhile -> fresh Solaar object
        self.assertTrue(d.online)
        self.assertEqual(d.battery().level, 42)
        self.assertTrue(devices[0].closed, "stale handle should be closed")

        d.refresh()  # healthy: no more recreation
        self.assertEqual(len(devices), 2)


if __name__ == "__main__":
    unittest.main()
