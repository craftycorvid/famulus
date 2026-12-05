#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Generates Famulus's SteelSeries definitions from an installed rivalcfg.

Run by hand, with rivalcfg 4.17.0 installed, from anywhere:

    python3 -I tools/rivalcfg-import/import.py

It rewrites crates/devicedb/devices/steelseries/*.toml: one file per rivalcfg
profile, with a mouse's wired and 2.4 GHz profiles sharing one. Running it
again with the same rivalcfg rewrites the same bytes. It fails, saying why, on
anything in rivalcfg it doesn't know, rather than guess.

rivalcfg is by Fabien Loison and contributors, under the WTFPL. The output is
data read from its device profiles; this script is Famulus's own.
"""

import importlib
import inspect
import json
import pkgutil
import re
import sys
from pathlib import Path

import rivalcfg
import rivalcfg.devices
from rivalcfg.color_helpers import parse_color_gradient_string, parse_color_string
from rivalcfg.handlers.buttons import layout_multimedia, layout_qwerty
from rivalcfg.helpers import parse_param_string
from rivalcfg.version import VERSION

EXPECTED_VERSION = "4.17.0"
AUTHOR = "Fabien Loison and contributors"
LICENCE = "WTFPL"

#: Keys of models tested on the maintainers' hardware (DESIGN section 10).
VERIFIED = {"aerox-9-wireless"}

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "crates/devicedb/devices/steelseries"

WIRED = "wired"
WIRELESS = "2.4 GHz"

#: A model name's mode, which the model's name leaves out.
MODE = re.compile(r"\s*\((wired|2\.4 GHz(?: wireless)?) mode\)$")

OUTPUT, FEATURE = 2, 3

#: rivalcfg's battery readers, by their source text, and the codec each is.
BATTERY_CODECS = {
    (
        '"level": lambda data: ((data[1] & ~_BATTERY_CHARGING_FLAG) - 1) * 5,',
        '"is_charging": lambda data: bool(data[1] & _BATTERY_CHARGING_FLAG),',
    ): "steelseries.battery_v1",
    (
        '"level": lambda data: int(data[0]),',
        '"is_charging": lambda data: bool(data[2]),',
    ): "steelseries.battery_v2",
}

PROFILE_KEYS = {"name", "models", "settings", "save_command", "battery_level", "firmware_version"}
MODEL_KEYS = {"name", "vendor_id", "product_id", "endpoint"}
COMMON_KEYS = {
    "label",
    "description",
    "cli",
    "report_type",
    "command",
    "command_suffix",
    "packet_length",
    "readback_length",
    "value_type",
    "default",
}
HANDLER_KEYS = {
    "choice": {"choices"},
    "range": {"input_range", "output_range", "range_length_byte"},
    "range_choice": {"input_range", "output_choices", "range_length_byte"},
    "multidpi_range": {
        "input_range",
        "output_range",
        "dpi_length_byte",
        "first_preset",
        "max_preset_count",
        "count_mode",
    },
    "multidpi_range_choice": {
        "input_range",
        "output_choices",
        "dpi_length_byte",
        "first_preset",
        "max_preset_count",
    },
    "multidpi_range_choice_xy": {
        "input_range",
        "output_choices",
        "dpi_length_byte",
        "first_preset",
        "max_preset_count",
        "xy_mapping",
    },
    "rgbcolor": set(),
    "reactive_rgbcolor": set(),
    "rgbgradient": {"rgbgradient_header", "led_id"},
    "rgbgradientv2": {"rgbgradientv2_header", "led_id"},
    "buttons": {
        "buttons",
        "button_field_length",
        "button_disable",
        "button_keyboard",
        "button_multimedia",
        "button_dpi_switch",
        "button_scroll_up",
        "button_scroll_down",
    },
    "none": set(),
}

#: Famulus kinds of rivalcfg's value types (the spec's table).
KINDS = {
    "choice": "choice",
    "range": "range",
    "range_choice": "range",
    "multidpi_range": "dpi_presets",
    "multidpi_range_choice": "dpi_presets",
    "multidpi_range_choice_xy": "dpi_presets",
    "rgbcolor": "color",
    "reactive_rgbcolor": "color",
    "rgbgradient": "gradient",
    "rgbgradientv2": "gradient",
    "buttons": "choice_map",
    "none": "action",
}

#: rivalcfg's limits on gradients: stops, and rgbgradientv2's longest duration.
GRADIENT_STOPS = 14
GRADIENT_V2_MAX_MS = 30000


class Unknown(Exception):
    """Something in rivalcfg this importer doesn't know how to convert."""


def fail(where, message):
    raise Unknown(f"{where}: {message}")


# Loading rivalcfg


def profiles():
    """Every device profile, by module name, in name order."""
    found = {}
    for module in pkgutil.iter_modules(rivalcfg.devices.__path__):
        if module.ispkg:
            continue  # devices/dpi: tables the profiles use
        found[module.name] = importlib.import_module("rivalcfg.devices." + module.name)
    return dict(sorted(found.items()))


def families(modules):
    """Profiles grouped by mouse: `x_wired` and `x_wireless` share `x`. A
    profile without its other half (`rival3_wireless`) is a family alone."""
    grouped = {}
    for name, module in modules.items():
        base = re.sub(r"_(wired|wireless)$", "", name)
        paired = {f"{base}_wired", f"{base}_wireless"} <= set(modules)
        grouped.setdefault(base if paired else name, []).append((name, module))
    return grouped


def model_connection(module_name, paired, model_name):
    """The connection a rivalcfg model is: its half of a pair, or its name's mode."""
    if paired:
        return WIRED if module_name.endswith("_wired") else WIRELESS
    mode = MODE.search(model_name)
    if not mode:
        return WIRED
    return WIRED if mode.group(1) == "wired" else WIRELESS


def plain_name(name):
    return MODE.sub("", name.replace("\xa0", " "))


def model_key(name):
    """The spec's rule: drop "SteelSeries ", "+" is the word "plus", other runs are "-"."""
    name = re.sub(r"^SteelSeries ", "", name)
    name = name.replace("+", " plus ").lower()
    return re.sub(r"[^a-z0-9]+", "-", name).strip("-")


# Values in Famulus form


def hex_color(color):
    if isinstance(color, (tuple, list)):
        r, g, b = color
    else:
        r, g, b = parse_color_string(color)
    return f"#{r:02x}{g:02x}{b:02x}"


def gradient(text):
    """An `rgbgradient(…)` string, or a colour, as a Famulus gradient."""
    if not text.strip().lower().startswith("rgbgradient"):
        return hex_color(text)
    params = parse_param_string(
        text,
        value_parsers={"rgbgradient": {"duration": int, "colors": parse_color_gradient_string}},
    )["rgbgradient"]
    stops = [[stop["pos"], hex_color(stop["color"])] for stop in params["colors"]]
    return {"duration": params.get("duration", 1000), "stops": stops}


def dpi_list(value, xy, where):
    if isinstance(value, (int, float)):
        items = [str(int(value))]
    elif isinstance(value, (list, tuple)):
        items = [str(v) for v in value]
    else:
        items = [v for v in value.replace(" ", "").split(",") if v]
    dpis = []
    for item in items:
        if xy and ":" in item:
            x, y = item.split(":")
            if x != y:
                fail(where, f"preset {item} has different x and y DPI")
            item = x
        dpis.append(int(item))
    return dpis


class Buttons:
    """A buttons setting's buttons and choices, resolved as rivalcfg resolves them."""

    def __init__(self, setting, where):
        self.where = where
        self.buttons = [(name.lower(), info) for name, info in setting["buttons"].items()]
        self.field_length = setting["button_field_length"]
        # Each choice: canonical value, label, bytes, aliases. rivalcfg looks
        # a value up in the buttons, then the specials, then the media keys,
        # then the keyboard: an earlier name hides a later one.
        self.names = {}
        listed = {"base": [], "keys": [], "media": []}

        def add(part, value, label, data, aliases=()):
            entry = self.names.get(value)
            if entry is None:
                entry = {"value": value, "label": label, "bytes": data, "aliases": []}
                self.names[value] = entry
                listed[part].append(entry)
            elif entry["bytes"] != data:
                # Shadowed, as in rivalcfg. Its aliases would still reach
                # these other bytes there, and Famulus has no choice for them.
                if aliases:
                    fail(self.where, f"{value!r} is {entry['bytes']}, but its aliases {data}")
                return
            # A name already taken by the same bytes keeps these aliases too.
            for alias in aliases:
                if alias not in self.names:
                    self.names[alias] = entry
                    entry["aliases"].append(alias)

        for name, info in self.buttons:
            add("base", name, button_label(name), [info["id"]])
        specials = [
            ("disabled", "Disabled", "button_disable", ["disable"]),
            ("dpi", "DPI switch", "button_dpi_switch", []),
            ("scrollup", "Scroll up", "button_scroll_up", []),
            ("scrolldown", "Scroll down", "button_scroll_down", ["scrolldwn", "scrolldn"]),
        ]
        for value, label, field, aliases in specials:
            if setting[field] is not None:
                add("base", value, label, [setting[field]], aliases)
        if setting["button_multimedia"] is not None:
            for entry in layout_entries(layout_multimedia, setting["button_multimedia"]):
                add("media", *entry)
        if setting["button_keyboard"] is not None:
            for entry in layout_entries(layout_qwerty, setting["button_keyboard"]):
                add("keys", *entry)
        # Listed as the spec lists them: buttons and specials, keys, media keys.
        self.choices = listed["base"] + listed["keys"] + listed["media"]

    def resolve(self, value):
        entry = self.names.get(str(value).lower())
        if entry is None:
            fail(self.where, f"unknown button, key or action {value!r}")
        return entry["value"]

    def mapping(self, value):
        """A `buttons(…)` string, or `default`, as a full Famulus map."""
        given = {}
        if isinstance(value, str) and value.lower() != "default":
            given = parse_param_string(value)["buttons"]
        elif isinstance(value, dict):
            given = value.get("buttons", {})
        given = {k.lower(): v for k, v in given.items() if k.lower() != "layout"}
        known = {name for name, _ in self.buttons}
        for name in given:
            if name not in known:
                fail(self.where, f"no button named {name!r}")
        out = []
        for name, info in self.buttons:
            chosen = given.get(name, "default")
            if str(chosen).lower() == "default":
                chosen = info["default"]
            out.append([name, self.resolve(chosen)])
        return out


def button_label(name):
    """`button6` is "Button 6", `scrollup` "Scroll up", `tiltleft` "Tilt left"."""
    match = re.fullmatch(r"button(\d+)", name)
    if match:
        return f"Button {match.group(1)}"
    for first in ("scroll", "tilt"):
        if name.startswith(first):
            return f"{first.capitalize()} {name[len(first):]}"
    fail(name, "a button name this importer can't label")


def layout_entries(layout, prefix):
    """(value, label, bytes, aliases) for each key of a rivalcfg layout."""
    aliases = {}
    for alias, ref in layout.aliases.items():
        aliases.setdefault(ref, []).append(alias.lower())
    return [
        (name.lower(), name, [prefix, code], sorted(aliases.get(name, [])))
        for name, code in layout.layout.items()
    ]


# Settings


def unit_from(description):
    found = re.search(r"\((minutes|seconds|ms|Hz|DPI)", description or "", re.I)
    if not found:
        return ""
    word = found.group(1)
    return {"minutes": " min", "seconds": " s"}.get(word.lower(), " " + word)


def group_role_unit(sid, value_type, description):
    if sid.startswith("sensitivity"):
        return "performance", "dpi", " DPI"
    if sid == "polling_rate":
        return "performance", "polling_rate", " Hz"
    if "timer" in sid:
        return "power", ("sleep_timer" if sid == "sleep_timer" else None), unit_from(description)
    lighting_words = ("color", "colour", "light", "effect", "led", "brightness")
    if value_type in ("rgbcolor", "reactive_rgbcolor", "rgbgradient", "rgbgradientv2") or any(
        w in sid for w in lighting_words
    ):
        return "lighting", None, unit_from(description)
    if value_type == "buttons" or "button" in sid or "btn" in sid:
        return "input", None, ""
    return "other", None, unit_from(description)


def choice_bytes(value):
    return list(value) if isinstance(value, (list, tuple)) else [value]


def choice_value(key):
    return int(key) if isinstance(key, str) and key.isdigit() else key


def convert_setting(sid, setting, where):
    """A rivalcfg setting as the fields of a Famulus [[setting]], minus its command."""
    value_type = setting.get("value_type") or "none"
    if value_type not in HANDLER_KEYS:
        fail(where, f"unknown value type {value_type!r}")
    extra = set(setting) - COMMON_KEYS - HANDLER_KEYS[value_type]
    if extra:
        fail(where, f"unknown {value_type} parameters {sorted(extra)}")
    if setting["report_type"] not in (OUTPUT, FEATURE):
        fail(where, f"report type {setting['report_type']}")
    description = setting.get("description", "")
    label = setting.get("label") or sid.replace("_", " ")
    group, role, unit = group_role_unit(sid, value_type, description)
    out = {
        "id": sid,
        "label": label[:1].upper() + label[1:],
        "description": description,
        "kind": KINDS[value_type],
        "group": group,
        "role": role,
        "unit": unit,
    }
    default = setting.get("default")
    codec = {"name": value_type}

    if value_type == "choice":
        out["choices"] = [
            {
                "value": choice_value(key),
                "label": f"{key}{unit if isinstance(choice_value(key), int) else ''}",
                "bytes": choice_bytes(data),
            }
            for key, data in setting["choices"].items()
        ]
        out["default"] = choice_value(default) if isinstance(default, str) else default
    elif value_type in ("range", "range_choice"):
        out["range"] = list(setting["input_range"])
        out["default"] = default
        codec["length"] = setting.get("range_length_byte", 1)
        if value_type == "range":
            codec["output"] = list(setting["output_range"])
        else:
            codec["output"] = sorted([k, v] for k, v in setting["output_choices"].items())
    elif value_type.startswith("multidpi"):
        out["range"] = list(setting["input_range"])
        out["max_items"] = setting["max_preset_count"]
        out["default"] = dpi_list(default, value_type.endswith("_xy"), where)
        codec["length"] = setting["dpi_length_byte"]
        codec["first_preset"] = setting["first_preset"]
        if value_type == "multidpi_range":
            codec["output"] = list(setting["output_range"])
            codec["count"] = setting["count_mode"]
        else:
            codec["output"] = sorted([k, v] for k, v in setting["output_choices"].items())
        if value_type.endswith("_xy"):
            codec["xy"] = setting["xy_mapping"]
    elif value_type == "rgbcolor":
        out["default"] = hex_color(default)
    elif value_type == "reactive_rgbcolor":
        out["allow_off"] = True
        out["default"] = "off" if str(default).lower() in ("off", "disable") else hex_color(default)
    elif value_type == "rgbgradient":
        header = dict(setting["rgbgradient_header"])
        out["range"] = [0, 256 ** header["duration_length"] - 1, 1]
        out["max_items"] = GRADIENT_STOPS
        out["default"] = gradient(default)
        codec.update(header)
        codec["led_id"] = setting["led_id"]
    elif value_type == "rgbgradientv2":
        header = dict(setting["rgbgradientv2_header"])
        out["range"] = [0, GRADIENT_V2_MAX_MS, 1]
        out["max_items"] = header.pop("maxgradient")
        out["default"] = gradient(default)
        codec.update(header)
        codec["led_id"] = setting["led_id"]
    elif value_type == "buttons":
        buttons = Buttons(setting, where)
        out["keys"] = [
            {"value": name, "label": button_label(name), "offset": info["offset"]}
            for name, info in buttons.buttons
        ]
        out["choices"] = buttons.choices
        out["default"] = buttons.mapping(default)
        codec["field_length"] = buttons.field_length
    elif value_type == "none":
        pass
    out["report"] = "feature" if setting["report_type"] == FEATURE else None
    out["suffix"] = list(setting.get("command_suffix", []))
    out["packet_length"] = setting.get("packet_length", 0)
    out["codec"] = codec
    return out


# Families


def request(where, info, with_battery=False):
    known = {"report_type", "command", "packet_length", "response_length", "readback_length"}
    if with_battery:
        known |= {"level", "is_charging"}
    extra = set(info) - known
    if extra:
        fail(where, f"unknown parameters {sorted(extra)}")
    if info["report_type"] not in (OUTPUT, FEATURE):
        fail(where, f"report type {info['report_type']}")
    out = {}
    if info["report_type"] == FEATURE:
        out["report"] = "feature"
    out["command"] = list(info["command"])
    if info.get("packet_length"):
        out["packet_length"] = info["packet_length"]
    if info.get("response_length"):
        out["response_length"] = info["response_length"]
    return out


def battery(where, module, info):
    key = tuple(inspect.getsource(info[k]).strip() for k in ("level", "is_charging"))
    codec = BATTERY_CODECS.get(key)
    if codec is None:
        fail(where, f"a battery reader this importer doesn't know: {key}")
    if getattr(module, "_BATTERY_CHARGING_FLAG", 0x80) != 0x80:
        fail(where, "a charging flag other than 0x80")
    out = request(where, info, with_battery=True)
    out["codec"] = codec
    return out


def readback(where, profile):
    """The one readback length of a profile's writes, or None."""
    lengths = {s.get("readback_length") for s in profile["settings"].values()}
    lengths.add(profile["save_command"].get("readback_length"))
    lengths.discard(0)
    if len(lengths) > 1:
        fail(where, f"writes with different readbacks: {lengths}")
    return lengths.pop()


def comparable(setting):
    return {k: v for k, v in setting.items() if k not in ("command", "readback_length")}


def convert_family(base, members):
    sources = [f"devices/{name}.py" for name, _ in members]
    where = base
    connections = {}
    models = {}
    settings = None
    commands = {}
    for name, module in members:
        profile = module.profile
        extra = set(profile) - PROFILE_KEYS
        if extra:
            fail(name, f"unknown profile keys {sorted(extra)}")
        over = set()
        interfaces = {}
        for model in profile["models"]:
            if set(model) - MODEL_KEYS:
                fail(name, f"unknown model keys {sorted(set(model) - MODEL_KEYS)}")
            connection = model_connection(
                name, len(members) > 1, model["name"].replace("\xa0", " ")
            )
            over.add(connection)
            interfaces.setdefault(connection, set()).add(model["endpoint"])
            plain = plain_name(model["name"])
            entry = models.setdefault(
                plain, {"key": model_key(plain), "name": plain, "usb": {}}
            )
            usb = f"{model['vendor_id']:04x}:{model['product_id']:04x}"
            entry["usb"].setdefault(connection, []).append(usb)
        for connection in over:
            if connection in connections:
                fail(name, f"a second {connection} profile")
            if len(interfaces[connection]) != 1:
                fail(name, f"models on different interfaces: {interfaces[connection]}")
            definition = {"interface": interfaces[connection].pop()}
            back = readback(name, profile)
            if back:
                definition["readback"] = back
            definition["save"] = request(f"{name} save_command", profile["save_command"])
            if "battery_level" in profile:
                definition["battery"] = battery(
                    f"{name} battery_level", module, profile["battery_level"]
                )
            if "firmware_version" in profile:
                definition["firmware"] = request(
                    f"{name} firmware_version", profile["firmware_version"]
                )
            connections[connection] = definition
        if settings is None:
            settings = profile["settings"]
        elif list(settings) != list(profile["settings"]) or any(
            comparable(settings[s]) != comparable(profile["settings"][s]) for s in settings
        ):
            fail(name, "settings that differ from its other connection's in more than command bytes")
        for sid, setting in profile["settings"].items():
            for connection in over:
                commands.setdefault(sid, {})[connection] = list(setting["command"])

    order = [c for c in (WIRED, WIRELESS) if c in connections]
    out_models = []
    for entry in models.values():
        entry["support"] = "verified" if entry["key"] in VERIFIED else "reported"
        entry["usb"] = {c: entry["usb"][c] for c in order if c in entry["usb"]}
        out_models.append(entry)
    out_settings = []
    for sid, setting in settings.items():
        converted = convert_setting(sid, setting, f"{base} {sid}")
        converted["command"] = {c: commands[sid][c] for c in order}
        out_settings.append(converted)
    return {
        "sources": sources,
        "models": out_models,
        "connections": {c: connections[c] for c in order},
        "settings": out_settings,
    }


# Writing TOML, by hand, so the output is the same bytes every time


def key(name):
    return name if re.fullmatch(r"[A-Za-z0-9_-]+", name) else json.dumps(name)


def byte(n):
    return f"0x{n:02X}"


def bytes_(data):
    return "[" + ", ".join(byte(b) for b in data) + "]"


def value(v):
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, int):
        return str(v)
    if isinstance(v, str):
        return json.dumps(v, ensure_ascii=False)
    if isinstance(v, list):
        return "[" + ", ".join(value(x) for x in v) + "]"
    if isinstance(v, dict):
        return "{ " + ", ".join(f"{key(k)} = {value(x)}" for k, x in v.items()) + " }"
    raise TypeError(v)


def request_toml(req):
    parts = []
    for k, v in req.items():
        parts.append(f"{k} = {bytes_(v) if k == 'command' else value(v)}")
    return "{ " + ", ".join(parts) + " }"


def wrapped(items, indent="  ", per_line=8):
    lines = []
    for i in range(0, len(items), per_line):
        lines.append(indent + ", ".join(items[i : i + per_line]) + ",")
    return "[\n" + "\n".join(lines) + "\n]"


def header(sources):
    words = (
        f"Generated by tools/rivalcfg-import from rivalcfg {VERSION}: "
        + ", ".join(sources)
        + f". rivalcfg is by {AUTHOR}, {LICENCE}. Don't edit by hand."
    ).split(" ")
    lines, line = [], "#"
    for word in words:
        if len(line) + 1 + len(word) > 100:
            lines.append(line)
            line = "#"
        line += " " + word
    lines.append(line)
    return "\n".join(lines) + "\n"


def family_toml(family):
    out = [header(family["sources"])]
    out.append(f"sources = {value(family['sources'])}\n")
    for model in family["models"]:
        out.append("[[model]]")
        out.append(f"key = {value(model['key'])}")
        out.append(f"name = {value(model['name'])}")
        out.append(f"support = {value(model['support'])}")
        out.append(f"usb = {value(model['usb'])}\n")
    for connection, definition in family["connections"].items():
        out.append(f"[connection.{key(connection)}]")
        out.append(f"interface = {definition['interface']}")
        if "readback" in definition:
            out.append(f"readback = {definition['readback']}")
        for field in ("save", "battery", "firmware"):
            if field in definition:
                out.append(f"{field} = {request_toml(definition[field])}")
        out.append("")
    for setting in family["settings"]:
        out.append(setting_toml(setting))
    return "\n".join(out).rstrip("\n") + "\n"


def setting_toml(s):
    lines = ["[[setting]]"]
    for field in ("id", "label", "description", "kind", "group", "role"):
        if s.get(field):
            lines.append(f"{field} = {value(s[field])}")
    if s["unit"]:
        lines.append(f"unit = {value(s['unit'])}")
    default = s.get("default")
    if s["kind"] == "choice_map" and default is not None:
        lines.append("default = " + wrapped([value(pair) for pair in default], per_line=4))
    elif default is not None:
        lines.append(f"default = {value(default)}")
    if "range" in s:
        lines.append(f"range = {value(s['range'])}")
    if "max_items" in s:
        lines.append(f"max_items = {s['max_items']}")
    if s.get("allow_off"):
        lines.append("allow_off = true")
    if s["report"]:
        lines.append(f"report = {value(s['report'])}")
    commands = ", ".join(f"{key(c)} = {bytes_(cmd)}" for c, cmd in s["command"].items())
    lines.append(f"command = {{ {commands} }}")
    if s["suffix"]:
        lines.append(f"suffix = {bytes_(s['suffix'])}")
    if s["packet_length"]:
        lines.append(f"packet_length = {s['packet_length']}")
    if "keys" in s:
        keys = [
            f"{{ value = {value(k['value'])}, label = {value(k['label'])}, offset = {k['offset']} }}"
            for k in s["keys"]
        ]
        lines.append("keys = " + wrapped(keys, per_line=1))
    if "choices" in s:
        choices = []
        for c in s["choices"]:
            text = f"{{ value = {value(c['value'])}, label = {value(c['label'])}, bytes = {bytes_(c['bytes'])}"
            if c.get("aliases"):
                text += f", aliases = {value(c['aliases'])}"
            choices.append(text + " }")
        lines.append("choices = " + wrapped(choices, per_line=1))
    codec = s["codec"]
    if "output" in codec and isinstance(codec["output"][0], list):
        lines.append("")
        lines.append("[setting.codec]")
        for k, v in codec.items():
            if k == "output":
                pairs = [f"[{a}, {byte(b) if b < 256 else b}]" for a, b in v]
                lines.append("output = " + wrapped(pairs, per_line=8))
            else:
                lines.append(f"{k} = {value(v)}")
    elif codec["name"] == "rgbgradient":
        lines.append("")
        lines.append("[setting.codec]")
        for k, v in codec.items():
            lines.append(f"{k} = {value(v)}")
    else:
        lines.append(f"codec = {value(codec)}")
    return "\n".join(lines) + "\n"


def main():
    if VERSION != EXPECTED_VERSION:
        sys.exit(f"rivalcfg {VERSION} is installed; this importer reads {EXPECTED_VERSION}")
    try:
        grouped = families(profiles())
        files = {f"{base}.toml": family_toml(convert_family(base, members)) for base, members in grouped.items()}
    except Unknown as e:
        sys.exit(f"rivalcfg-import: {e}")
    OUT.mkdir(parents=True, exist_ok=True)
    for old in OUT.glob("*.toml"):
        if old.name not in files:
            old.unlink()
    for name, text in files.items():
        (OUT / name).write_text(text, encoding="utf-8")
    print(f"rivalcfg-import: {len(files)} files in {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
