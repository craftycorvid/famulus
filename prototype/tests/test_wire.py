# SPDX-License-Identifier: GPL-3.0-or-later
"""Round-trip tests for the service <-> UI encoding, using Solaar's real NamedInt types."""

import json
import unittest

from famulus import wire
from famulus.model import Choice, Group, Kind, SettingSpec

from logitech_receiver.common import NamedInts


def roundtrip(obj):
    return json.loads(json.dumps(obj))


def test_choice_restores_original_namedint():
    rates = NamedInts(**{"1ms": 1, "2ms": 2, "4ms": 4})
    spec = SettingSpec("report_rate", "Report rate", Kind.CHOICE, choices=[Choice(c, str(c)) for c in rates])
    ui_spec = wire.spec_from_wire(roundtrip(wire.spec_to_wire(spec)))
    picked = ui_spec.choices[1].value  # what the UI would send back
    restored = wire.restore_value(spec, roundtrip(wire.value_to_wire(ui_spec, picked)))
    assert restored is spec.choices[1].value
    assert str(restored) == "2ms"


def test_multi_range_dict_keys_survive_json():
    keys = NamedInts(**{"32Hz": 0, "64Hz": 1})
    spec = SettingSpec("equalizer", "EQ", Kind.MULTI_RANGE, Group.AUDIO, minimum=-12, maximum=12,
                       keys=[(k, str(k)) for k in keys])
    device_value = {keys[0]: 3, keys[1]: -2}
    ui_value = wire.value_from_wire(spec, roundtrip(wire.value_to_wire(spec, device_value)))
    assert ui_value == {0: 3, 1: -2}
    ui_value[1] = 5
    restored = wire.restore_value(spec, roundtrip(wire.value_to_wire(spec, ui_value)))
    assert restored == {0: 3, 1: 5}
    assert all(type(k) is type(keys[0]) for k in restored)


def test_choice_map_write_tuple():
    keys = NamedInts(X=0, Y=1)
    dpis = NamedInts.list([400, 800, 1600])
    spec = SettingSpec("dpi_extended", "DPI", Kind.CHOICE_MAP, keys=[(k, str(k)) for k in keys],
                       key_choices={k: [Choice(c, str(c)) for c in dpis] for k in keys})
    restored_key, restored_item = wire.restore_value(spec, roundtrip(wire.value_to_wire(spec, (1, 800))))
    assert restored_key is keys[1] and int(restored_item) == 800


def test_spec_roundtrip_preserves_fields():
    spec = SettingSpec("sensitivity", "Sensitivity", Kind.DPI_PRESETS, Group.PERFORMANCE, minimum=100,
                       maximum=18000, step=100, max_items=5, unit=" DPI", readable=False)
    assert wire.spec_from_wire(roundtrip(wire.spec_to_wire(spec))) == spec


def test_logitech_rate_labels():
    from famulus.backends.logitech import _eq_label, _rate_label

    assert _rate_label("1ms") == "1000 Hz"
    assert _rate_label("125us") == "8000 Hz"
    assert _rate_label("8ms") == "125 Hz"
    assert _eq_label("16000Hz") == "16k"
    assert _eq_label("125Hz") == "125"


def test_steelseries_profiles_all_map():
    """Every rivalcfg profile should produce specs without crashing."""
    from rivalcfg import devices as rdevices
    from famulus.backends.steelseries import SteelSeriesMouse

    for (vid, pid), profile in rdevices.PROFILES.items():
        m = SteelSeriesMouse.__new__(SteelSeriesMouse)
        m.name = profile["name"]
        specs = [m._spec_for(n, i) for n, i in profile["settings"].items()]
        assert all(s is not None for s in specs), profile["name"]


class WireTests(unittest.TestCase):
    test_choice_restores_original_namedint = staticmethod(test_choice_restores_original_namedint)
    test_multi_range_dict_keys_survive_json = staticmethod(test_multi_range_dict_keys_survive_json)
    test_choice_map_write_tuple = staticmethod(test_choice_map_write_tuple)
    test_spec_roundtrip_preserves_fields = staticmethod(test_spec_roundtrip_preserves_fields)
    test_logitech_rate_labels = staticmethod(test_logitech_rate_labels)
    test_steelseries_profiles_all_map = staticmethod(test_steelseries_profiles_all_map)


if __name__ == "__main__":
    unittest.main()
