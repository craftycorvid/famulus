# SPDX-License-Identifier: GPL-3.0-or-later
"""Widgets for each SettingSpec kind.

Each `Binding` owns one or more rows, knows how to display a value without
re-triggering a write (`set_value`), and reports user edits through
`on_change(value)`. Edits are debounced so dragging a slider doesn't flood the
device (or, for SteelSeries mice, its flash memory) with writes.
"""

from __future__ import annotations

import bisect
from collections import Counter
from typing import Any, Callable

from gi.repository import Adw, Gdk, GLib, Gtk

from ..model import Choice, Kind, SettingSpec

DEBOUNCE_MS = 250

_KEY_LABELS = {"X": "X axis", "Y": "Y axis", "LOD": "Lift-off distance"}


class Binding:
    def __init__(self, spec: SettingSpec, on_change: Callable[[SettingSpec, Any], None]):
        self.spec = spec
        self._on_change = on_change
        self._updating = False
        self._pending: Any = None
        self._timer = 0
        self.generation = 0  # bumped on every user edit; stale write results are ignored
        self.rows: list[Gtk.Widget] = []

    # programmatic update
    def set_value(self, value: Any) -> None:
        self._updating = True
        try:
            self._show(value)
        finally:
            self._updating = False

    def _show(self, value: Any) -> None:
        raise NotImplementedError

    # user edit
    def _changed(self, value: Any, debounce: bool = True) -> None:
        if self._updating:
            return
        self.generation += 1
        self._pending = value
        if self._timer:
            GLib.source_remove(self._timer)
            self._timer = 0
        if not debounce:
            self._flush()
            return
        self._timer = GLib.timeout_add(DEBOUNCE_MS, self._flush)

    def _flush(self):
        self._timer = 0
        self._on_change(self.spec, self._pending)
        return GLib.SOURCE_REMOVE

    def set_sensitive(self, sensitive: bool) -> None:
        for r in self.rows:
            r.set_sensitive(sensitive)


def _subtitle(spec: SettingSpec) -> str:
    return GLib.markup_escape_text(spec.description or "")


# ---------------------------------------------------------------------------


class ToggleBinding(Binding):
    def __init__(self, spec, on_change):
        super().__init__(spec, on_change)
        self.row = Adw.SwitchRow(title=spec.label, subtitle=_subtitle(spec))
        self.row.connect("notify::active", lambda r, _p: self._changed(r.get_active(), debounce=False))
        self.rows = [self.row]

    def _show(self, value):
        self.row.set_active(bool(value))


def _numeric_choices(choices: list[Choice]) -> bool:
    return len(choices) > 24 and all(isinstance(c.value, int) for c in choices)


class _ChoiceWidget:
    """Either a ComboRow, or a SpinRow that snaps to valid values when the
    choice list is a long numeric series (e.g. Logitech DPI steps)."""

    def __init__(self, title: str, subtitle: str, choices: list[Choice], on_pick: Callable[[Any], None]):
        self.choices = choices
        self._on_pick = on_pick
        self._guard = False
        if _numeric_choices(choices):
            self._values = sorted(int(c.value) for c in choices)
            diffs = Counter(b - a for a, b in zip(self._values, self._values[1:]))
            step = diffs.most_common(1)[0][0] if diffs else 1
            self.row = Adw.SpinRow.new_with_range(self._values[0], self._values[-1], step)
            self.row.set_title(title)
            self.row.set_subtitle(subtitle)
            self.row.connect("notify::value", self._spin_changed)
            self.kind = "spin"
        else:
            self.row = Adw.ComboRow(title=title, subtitle=subtitle)
            self.row.set_model(Gtk.StringList.new([c.label for c in choices]))
            self.row.set_enable_search(len(choices) > 12)
            self.row.connect("notify::selected", self._combo_changed)
            self.kind = "combo"

    def show(self, value):
        self._guard = True
        try:
            if value is None:
                return
            if self.kind == "spin":
                self.row.set_value(int(value))
            else:
                for i, c in enumerate(self.choices):
                    if c.value == value or str(c.value) == str(value):
                        self.row.set_selected(i)
                        break
        finally:
            self._guard = False

    def _nearest(self, v: int) -> int:
        i = bisect.bisect_left(self._values, v)
        cands = self._values[max(0, i - 1) : i + 1]
        return min(cands, key=lambda c: abs(c - v))

    def _spin_changed(self, row, _p):
        if self._guard:
            return
        v = self._nearest(round(row.get_value()))
        if v != row.get_value():
            self._guard = True
            row.set_value(v)
            self._guard = False
        choice = next(c for c in self.choices if int(c.value) == v)
        self._on_pick(choice.value)

    def _combo_changed(self, row, _p):
        if self._guard:
            return
        i = row.get_selected()
        if 0 <= i < len(self.choices):
            self._on_pick(self.choices[i].value)


class ChoiceBinding(Binding):
    def __init__(self, spec, on_change):
        super().__init__(spec, on_change)
        self.w = _ChoiceWidget(spec.label, _subtitle(spec), spec.choices, lambda v: self._changed(v))
        self.rows = [self.w.row]

    def _show(self, value):
        self.w.show(value)


class RangeBinding(Binding):
    def __init__(self, spec, on_change):
        super().__init__(spec, on_change)
        self.adj = Gtk.Adjustment(
            value=spec.minimum,
            lower=spec.minimum,
            upper=spec.maximum,
            step_increment=spec.step,
            page_increment=spec.step * 10,
        )
        row = Adw.ActionRow(title=spec.label, subtitle=_subtitle(spec))
        box = Gtk.Box(spacing=8, valign=Gtk.Align.CENTER)
        span = (spec.maximum - spec.minimum) / max(spec.step, 1)
        if span <= 400:  # slider only makes sense for modest ranges
            scale = Gtk.Scale(adjustment=self.adj, draw_value=False, width_request=200, round_digits=0)
            box.append(scale)
        spin = Gtk.SpinButton(adjustment=self.adj, digits=0, numeric=True, valign=Gtk.Align.CENTER)
        box.append(spin)
        if spec.unit:
            box.append(Gtk.Label(label=spec.unit.strip(), css_classes=["dim-label"]))
        row.add_suffix(box)
        self.adj.connect("value-changed", self._adj_changed)
        self.rows = [row]

    def _snap(self, v: float) -> int:
        s = self.spec
        return int(s.minimum + round((v - s.minimum) / s.step) * s.step)

    def _adj_changed(self, adj):
        v = self._snap(adj.get_value())
        if v != adj.get_value():
            adj.set_value(v)  # re-enters with snapped value
            return
        self._changed(v)

    def _show(self, value):
        if value is not None:
            self.adj.set_value(int(value))


class MultiRangeBinding(Binding):
    """Equalizer-style: a row of vertical sliders."""

    def __init__(self, spec, on_change):
        super().__init__(spec, on_change)
        self._values: dict[Any, int] = {}
        self._scales: dict[Any, tuple[Gtk.Scale, Gtk.Label]] = {}

        header = Adw.ActionRow(title=spec.label, subtitle=_subtitle(spec))
        if spec.minimum <= 0 <= spec.maximum:
            reset = Gtk.Button(label="Flat", valign=Gtk.Align.CENTER, css_classes=["flat"])
            reset.connect("clicked", self._flatten)
            header.add_suffix(reset)

        bands = Gtk.Box(homogeneous=True, spacing=4, margin_top=12, margin_bottom=12, margin_start=12, margin_end=12)
        for key, label in spec.keys:
            col = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
            val = Gtk.Label(label="0", css_classes=["caption", "numeric"])
            scale = Gtk.Scale.new_with_range(Gtk.Orientation.VERTICAL, spec.minimum, spec.maximum, spec.step)
            scale.set_inverted(True)
            scale.set_draw_value(False)
            scale.set_round_digits(0)
            scale.set_size_request(-1, 150)
            if spec.minimum < 0 < spec.maximum:
                scale.add_mark(0, Gtk.PositionType.RIGHT, None)
            scale.connect("value-changed", self._band_changed, key)
            col.append(val)
            col.append(scale)
            col.append(Gtk.Label(label=label, css_classes=["caption", "dim-label"]))
            bands.append(col)
            self._scales[key] = (scale, val)

        body = Gtk.ListBoxRow(activatable=False, selectable=False, child=bands)
        self.rows = [header, body]

    def _band_changed(self, scale, key):
        v = int(round(scale.get_value()))
        self._scales[key][1].set_label(f"{v:+d}" if self.spec.minimum < 0 else str(v))
        if self._updating:
            return
        self._values[key] = v
        self._changed(dict(self._values))

    def _flatten(self, _btn):
        for key, (scale, _l) in self._scales.items():
            self._updating = True
            scale.set_value(0)
            self._updating = False
            self._values[key] = 0
        self._changed(dict(self._values), debounce=False)

    def _show(self, value):
        if not isinstance(value, dict):
            return
        self._values = {}
        for key, _label in self.spec.keys:
            v = value.get(key, value.get(int(key)) if isinstance(key, int) else None)
            if v is None:
                continue
            self._values[key] = int(v)
            self._scales[key][0].set_value(int(v))


class ChoiceMapBinding(Binding):
    """Several keyed choices, e.g. Logitech dpi_extended {X, Y, LOD}."""

    def __init__(self, spec, on_change):
        super().__init__(spec, on_change)
        self.expander = Adw.ExpanderRow(title=spec.label, subtitle=_subtitle(spec))
        self.expander.set_expanded(len(spec.keys) <= 3)
        self._widgets: dict[Any, _ChoiceWidget] = {}
        for key, label in spec.keys:
            w = _ChoiceWidget(
                _KEY_LABELS.get(label, label), "", spec.key_choices.get(key, []), lambda v, k=key: self._pick(k, v)
            )
            self._widgets[key] = w
            self.expander.add_row(w.row)
        self.rows = [self.expander]

    def _pick(self, key, value):
        # Each key is written individually: value is (key, choice)
        self._changed((key, value))

    def _show(self, value):
        if not isinstance(value, dict):
            return
        for key, w in self._widgets.items():
            if key in value:
                w.show(value[key])
        if self.spec.id.startswith("dpi"):  # summarise as "800 × 800 DPI"
            axes = [value[k] for k, label in self.spec.keys if label in ("X", "Y") and k in value]
            if axes:
                self.expander.set_subtitle(" × ".join(str(a) for a in axes) + " DPI")


class DpiPresetsBinding(Binding):
    def __init__(self, spec, on_change):
        super().__init__(spec, on_change)
        self.expander = Adw.ExpanderRow(title=spec.label, subtitle="")
        self.expander.set_expanded(True)
        self._value_rows: list[Adw.SpinRow] = []
        self._values: list[int] = []
        self.add_btn = Gtk.Button(
            icon_name="list-add-symbolic", valign=Gtk.Align.CENTER, tooltip_text="Add preset", css_classes=["flat"]
        )
        self.add_btn.connect("clicked", self._add)
        self.expander.add_suffix(self.add_btn)
        self.rows = [self.expander]

    def _rebuild(self):
        for r in self._value_rows:
            self.expander.remove(r)
        self._value_rows = []
        s = self.spec
        for i, v in enumerate(self._values):
            row = Adw.SpinRow.new_with_range(s.minimum, s.maximum, s.step)
            row.set_title(f"Preset {i + 1}")
            row.set_value(v)
            row.connect("notify::value", self._edit, i)
            if len(self._values) > 1:
                rm = Gtk.Button(
                    icon_name="user-trash-symbolic", valign=Gtk.Align.CENTER, css_classes=["flat"], tooltip_text="Remove"
                )
                rm.connect("clicked", self._remove, i)
                row.add_suffix(rm)
            self.expander.add_row(row)
            self._value_rows.append(row)
        self.add_btn.set_sensitive(len(self._values) < s.max_items)
        self._update_subtitle()

    def _update_subtitle(self):
        self.expander.set_subtitle(
            " · ".join(str(v) for v in self._values) + f"{self.spec.unit}  (max {self.spec.max_items} presets)"
        )

    def _edit(self, row, _p, i):
        if self._updating:
            return
        s = self.spec
        v = int(s.minimum + round((row.get_value() - s.minimum) / s.step) * s.step)
        self._values[i] = v
        self._update_subtitle()
        self._changed(list(self._values))

    def _add(self, _btn):
        nxt = min((self._values[-1] if self._values else 400) * 2, self.spec.maximum)
        self._values.append(nxt)
        self.set_value(self._values)
        self._changed(list(self._values), debounce=False)

    def _remove(self, _btn, i):
        del self._values[i]
        self.set_value(self._values)
        self._changed(list(self._values), debounce=False)

    def _show(self, value):
        self._values = [int(v) for v in (value or [])] or [self.spec.minimum]
        self._rebuild()


def _rgba(hex_: str) -> Gdk.RGBA:
    c = Gdk.RGBA()
    c.parse(hex_)
    return c


def _hex(c: Gdk.RGBA) -> str:
    return "#{:02x}{:02x}{:02x}".format(*(round(x * 255) for x in (c.red, c.green, c.blue)))


class ColorBinding(Binding):
    def __init__(self, spec, on_change):
        super().__init__(spec, on_change)
        row = Adw.ActionRow(title=spec.label, subtitle=_subtitle(spec))
        dialog = Gtk.ColorDialog(with_alpha=False)
        self.button = Gtk.ColorDialogButton(dialog=dialog, valign=Gtk.Align.CENTER)
        self.button.connect("notify::rgba", self._color_changed)
        self.switch = None
        if spec.allow_off:
            self.switch = Gtk.Switch(valign=Gtk.Align.CENTER)
            self.switch.connect("notify::active", self._switch_changed)
            row.add_suffix(self.switch)
        row.add_suffix(self.button)
        self.rows = [row]

    def _color_changed(self, btn, _p):
        if self.switch is not None and not self.switch.get_active():
            return
        self._changed(_hex(btn.get_rgba()))

    def _switch_changed(self, sw, _p):
        self.button.set_sensitive(sw.get_active())
        self._changed(_hex(self.button.get_rgba()) if sw.get_active() else None, debounce=False)

    def _show(self, value):
        if self.switch is not None:
            self.switch.set_active(value is not None)
            self.button.set_sensitive(value is not None)
        if value is not None:
            self.button.set_rgba(_rgba(value))


class ActionBinding(Binding):
    def __init__(self, spec, on_change):
        super().__init__(spec, on_change)
        row = Adw.ActionRow(title=spec.label, subtitle=_subtitle(spec))
        btn = Gtk.Button(label="Apply", valign=Gtk.Align.CENTER)
        btn.connect("clicked", lambda _b: self._changed(None, debounce=False))
        row.add_suffix(btn)
        self.rows = [row]

    def _show(self, value):
        pass


class TextBinding(Binding):
    def __init__(self, spec, on_change):
        super().__init__(spec, on_change)
        self.row = Adw.EntryRow(title=spec.label, show_apply_button=True)
        if spec.description:
            self.row.set_tooltip_text(spec.description)
        self.row.connect("apply", lambda r: self._changed(r.get_text(), debounce=False))
        self.rows = [self.row]

    def _show(self, value):
        self.row.set_text("" if value is None else str(value))


_BINDINGS = {
    Kind.TOGGLE: ToggleBinding,
    Kind.CHOICE: ChoiceBinding,
    Kind.RANGE: RangeBinding,
    Kind.MULTI_RANGE: MultiRangeBinding,
    Kind.CHOICE_MAP: ChoiceMapBinding,
    Kind.DPI_PRESETS: DpiPresetsBinding,
    Kind.COLOR: ColorBinding,
    Kind.ACTION: ActionBinding,
    Kind.TEXT: TextBinding,
}


def make_binding(spec: SettingSpec, on_change) -> Binding:
    return _BINDINGS[spec.kind](spec, on_change)
