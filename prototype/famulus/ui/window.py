# SPDX-License-Identifier: GPL-3.0-or-later
from __future__ import annotations

import logging
from dataclasses import dataclass
from typing import Any

from gi.repository import Adw, Gio, GLib, Gtk

from .. import wire
from ..client import ServiceClient
from ..model import Battery, BatteryState, Group, Kind, SettingSpec
from .rows import Binding, make_binding

log = logging.getLogger(__name__)

POLL_SECONDS = 15  # battery / wake-up refresh
HOTPLUG_SECONDS = 3  # cheap hidapi enumeration to notice plug/unplug

_KIND_ICONS = {
    "mouse": "input-mouse-symbolic",
    "keyboard": "input-keyboard-symbolic",
    "headset": "audio-headset-symbolic",
    "headphones": "audio-headphones-symbolic",
    "receiver": "network-wireless-symbolic",
}

_CSS = """
.device-hero { padding: 6px 0 12px 0; }
.device-hero .hero-icon { color: @accent_color; }
.battery-low { color: @error_color; }
"""


def _battery_icon(b: Battery | None) -> Gio.Icon:
    """Icon themes disagree on battery names (Adwaita: battery-level-70-symbolic,
    Breeze: battery-070-symbolic), so offer several and let GTK pick."""
    if b is None or b.level is None:
        names = ["battery-missing-symbolic"]
    elif b.state == BatteryState.FULL:
        names = ["battery-level-100-charged-symbolic", "battery-full-charged-symbolic"]
    else:
        lvl = max(0, min(100, int(round(b.level / 10.0)) * 10))
        chg = "-charging" if b.state == BatteryState.CHARGING else ""
        legacy = "full" if lvl >= 90 else "good" if lvl >= 40 else "low" if lvl >= 20 else "caution"
        names = [
            f"battery-level-{lvl}{chg}-symbolic",
            f"battery-{lvl:03d}{chg}-symbolic",
            f"battery-{legacy}{chg}-symbolic",
            "battery-symbolic",
        ]
    return Gio.ThemedIcon.new_from_names(names)


def _battery_text(b: Battery | None) -> str:
    if b is None or b.level is None:
        return ""
    return f"{b.level}%"


def _battery_status(b: Battery) -> str:
    parts = [{"charging": "Charging", "discharging": "On battery", "full": "Fully charged"}.get(b.state.value, "")]
    if b.voltage_mv:
        parts.append(f"{b.voltage_mv / 1000:.2f} V")
    return " · ".join(p for p in parts if p)


# ---------------------------------------------------------------------------


@dataclass
class DeviceSummary:
    """What the UI knows about a device; the real object lives in the service."""

    uid: str
    name: str
    brand: str
    kind: str
    connection: str
    online: bool

    @classmethod
    def from_wire(cls, d: dict) -> "DeviceSummary":
        return cls(d["uid"], d["name"], d["brand"], d["kind"], d["connection"], d["online"])


class DeviceRow(Gtk.ListBoxRow):
    def __init__(self, device: DeviceSummary):
        super().__init__()
        self.device = device
        box = Gtk.Box(spacing=12, margin_top=8, margin_bottom=8, margin_start=6, margin_end=6)
        box.append(Gtk.Image(icon_name=_KIND_ICONS.get(device.kind, "input-gaming-symbolic"), pixel_size=24))
        text = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, hexpand=True, valign=Gtk.Align.CENTER)
        title = Gtk.Label(label=device.name, xalign=0, ellipsize=3, css_classes=["heading"])
        self.subtitle = Gtk.Label(xalign=0, ellipsize=3, css_classes=["caption", "dim-label"])
        text.append(title)
        text.append(self.subtitle)
        box.append(text)
        self.batt_icon = Gtk.Image(pixel_size=16)
        self.batt_label = Gtk.Label(css_classes=["caption", "numeric"])
        bb = Gtk.Box(spacing=4, valign=Gtk.Align.CENTER)
        bb.append(self.batt_icon)
        bb.append(self.batt_label)
        box.append(bb)
        self.set_child(box)
        self.update(None)

    def update(self, battery: Battery | None):
        d = self.device
        status = d.brand if d.online else f"{d.brand} · asleep or off"
        self.subtitle.set_label(status)
        self.batt_icon.set_visible(battery is not None)
        self.batt_label.set_label(_battery_text(battery))
        self.batt_icon.set_from_gicon(_battery_icon(battery))
        low = battery is not None and battery.level is not None and battery.level <= 15
        for w in (self.batt_icon, self.batt_label):
            (w.add_css_class if low else w.remove_css_class)("battery-low")


class DevicePage(Adw.Bin):
    """Settings page for one device, built from a service snapshot."""

    def __init__(self, window: "FamulusWindow", device: DeviceSummary, snapshot: dict):
        super().__init__()
        self.window = window
        self.device = device
        self.bindings: dict[str, Binding] = {}

        page = Adw.PreferencesPage()
        page.add(self._hero(wire.battery_from_wire(snapshot.get("battery"))))

        specs: list[SettingSpec] = [wire.spec_from_wire(s) for s in snapshot["specs"]]
        values: dict[str, Any] = {
            s.id: wire.value_from_wire(s, snapshot["values"][s.id]) for s in specs if s.id in snapshot["values"]
        }
        errors: dict[str, str] = snapshot["errors"]

        self.specs = {sp.id: sp for sp in specs}
        noted = False
        for group in Group:
            gspecs = [s for s in specs if s.group == group]
            if not gspecs:
                continue
            pg = Adw.PreferencesGroup(title=GLib.markup_escape_text(group.value))
            if any(not s.readable for s in gspecs) and not noted:
                noted = True
                pg.set_description(
                    "This device can't report its settings, so these are the last values applied by "
                    "famulus or rivalcfg."
                )
            locked: list[tuple[SettingSpec, str]] = []
            for spec in gspecs:
                b = make_binding(spec, self._on_change)
                if spec.id in values:
                    b.set_value(values[spec.id])
                if spec.id in errors and spec.readable:
                    b.set_sensitive(False)
                    b.rows[0].set_tooltip_text(f"Could not read: {errors[spec.id]}")
                lock = self._lock_reason(spec, values)
                if lock:
                    b.set_sensitive(False)
                    b.rows[0].set_tooltip_text(lock)
                    locked.append((spec, lock))
                for r in b.rows:
                    pg.add(r)
                self.bindings[spec.id] = b
            if locked:
                labels = [sp.label for sp, _ in locked]
                names = labels[0] if len(labels) == 1 else ", ".join(labels[:-1]) + " and " + labels[-1]
                verb = "is" if len(labels) == 1 else "are"
                reason = locked[0][1] if len(labels) == 1 else locked[0][1].replace("change it", "change them")
                pg.set_description(GLib.markup_escape_text(f"{names} {verb} {reason}"))
            page.add(pg)

        if not specs:
            pg = Adw.PreferencesGroup()
            pg.add(Adw.ActionRow(title="No configurable settings exposed for this device yet"))
            page.add(pg)

        info = snapshot.get("info") or {}
        if info:
            pg = Adw.PreferencesGroup(title="Device")
            for k, v in info.items():
                row = Adw.ActionRow(title=k, subtitle=GLib.markup_escape_text(v), css_classes=["property"])
                row.set_subtitle_selectable(True)
                pg.add(row)
            page.add(pg)

        self.set_child(page)

    def _lock_reason(self, spec: SettingSpec, values: dict[str, Any]) -> str | None:
        """If another setting currently overrides `spec`, explain how to unlock it."""
        ctl = self.specs.get(spec.locked_by) if spec.locked_by else None
        if ctl is None or spec.locked_by not in values:
            return None
        current = values[spec.locked_by]
        if current in spec.unlocked_values:
            return None
        cur_label = next((c.label for c in ctl.choices if c.value == current), str(current))
        unlock_label = next((c.label for c in ctl.choices if c.value in spec.unlocked_values), "off")
        return f"controlled by {ctl.label} ({cur_label}). Set {ctl.label} to {unlock_label} to change it here."

    def _hero(self, battery: Battery | None) -> Adw.PreferencesGroup:
        d = self.device
        g = Adw.PreferencesGroup()
        box = Gtk.Box(spacing=18, css_classes=["device-hero"])
        box.append(
            Gtk.Image(
                icon_name=_KIND_ICONS.get(d.kind, "input-gaming-symbolic"), pixel_size=64, css_classes=["hero-icon"]
            )
        )
        text = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, valign=Gtk.Align.CENTER, hexpand=True)
        text.append(Gtk.Label(label=d.name, xalign=0, wrap=True, css_classes=["title-2"]))
        text.append(Gtk.Label(label=f"{d.brand} {d.kind} · {d.connection}", xalign=0, css_classes=["dim-label"]))
        box.append(text)

        self.batt_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4, valign=Gtk.Align.CENTER)
        top = Gtk.Box(spacing=6, halign=Gtk.Align.END)
        self.batt_icon = Gtk.Image(pixel_size=20)
        self.batt_pct = Gtk.Label(css_classes=["title-3", "numeric"])
        top.append(self.batt_icon)
        top.append(self.batt_pct)
        self.batt_bar = Gtk.LevelBar(min_value=0, max_value=100, width_request=140)
        # GTK colours the bar by the first offset >= value: <=15 low, otherwise high.
        for name in ("low", "high", "full"):
            self.batt_bar.remove_offset_value(name)
        self.batt_bar.add_offset_value("low", 15)
        self.batt_bar.add_offset_value("high", 100)
        self.batt_status = Gtk.Label(xalign=1, css_classes=["caption", "dim-label"])
        self.batt_box.append(top)
        self.batt_box.append(self.batt_bar)
        self.batt_box.append(self.batt_status)
        box.append(self.batt_box)
        g.add(box)
        self.update_battery(battery)
        return g

    def update_battery(self, b: Battery | None):
        self.batt_box.set_visible(b is not None)
        if b is None:
            return
        self.batt_icon.set_from_gicon(_battery_icon(b))
        self.batt_pct.set_label(_battery_text(b))
        self.batt_bar.set_value(b.level or 0)
        self.batt_status.set_label(_battery_status(b))

    def _on_change(self, spec: SettingSpec, value: Any):
        binding = self.bindings[spec.id]
        gen = binding.generation
        uid = self.device.uid
        svc = self.window.service

        def done(result):
            if any(sp.locked_by == spec.id for sp in self.specs.values()):
                # e.g. onboard profiles switched: dependent settings change value and lock state
                self.window._load_selected()
                return
            if spec.kind != Kind.ACTION and binding.generation == gen and result is not None:
                binding.set_value(wire.value_from_wire(spec, result))

        def failed(err: Exception):
            self.window.toast(f"{spec.label}: {err}")
            log.warning("write %s=%r failed: %s", spec.id, value, err)
            if spec.readable:  # show the real value again
                svc.call(
                    "read", {"uid": uid, "sid": spec.id}, lambda v: binding.set_value(wire.value_from_wire(spec, v))
                )

        svc.call("write", {"uid": uid, "sid": spec.id, "value": wire.value_to_wire(spec, value)}, done, failed)


class FamulusWindow(Adw.ApplicationWindow):
    def __init__(self, app: Adw.Application, service: ServiceClient):
        super().__init__(application=app, title="Famulus", default_width=1040, default_height=760)
        self.service = service
        self.devices: list[DeviceSummary] = []
        self.rows: dict[str, DeviceRow] = {}
        self.current: DevicePage | None = None
        self.selected_uid: str | None = None
        self._hid_sig = None
        self._scanning = False

        css = Gtk.CssProvider()
        css.load_from_string(_CSS)
        Gtk.StyleContext.add_provider_for_display(self.get_display(), css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)

        # --- sidebar
        self.listbox = Gtk.ListBox(css_classes=["navigation-sidebar"])
        self.listbox.connect("row-selected", self._row_selected)
        self.side_stack = Gtk.Stack()
        self.side_stack.add_named(Gtk.ScrolledWindow(child=self.listbox, vexpand=True), "list")
        spinner = Adw.Spinner(width_request=32, height_request=32, halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER)
        self.side_stack.add_named(spinner, "loading")

        refresh = Gtk.Button(icon_name="view-refresh-symbolic", tooltip_text="Rescan devices")
        refresh.connect("clicked", lambda _b: self.rescan())
        side_header = Adw.HeaderBar()
        side_header.pack_start(refresh)
        side_view = Adw.ToolbarView(content=self.side_stack)
        side_view.add_top_bar(side_header)
        sidebar_page = Adw.NavigationPage(title="Devices", child=side_view)

        # --- content
        self.content_header = Adw.HeaderBar()
        self.content_stack = Gtk.Stack(transition_type=Gtk.StackTransitionType.CROSSFADE)
        self.content_stack.add_named(
            Adw.StatusPage(
                icon_name="input-gaming-symbolic",
                title="Famulus",
                description="Select a device to configure it.",
            ),
            "empty",
        )
        self.content_stack.add_named(
            Adw.Spinner(width_request=48, height_request=48, halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER),
            "loading",
        )
        self.offline_page = Adw.StatusPage(icon_name="weather-clear-night-symbolic", title="Device is asleep")
        retry = Gtk.Button(label="Try again", halign=Gtk.Align.CENTER, css_classes=["pill", "suggested-action"])
        retry.connect("clicked", lambda _b: self._load_selected())
        self.offline_page.set_child(retry)
        self.content_stack.add_named(self.offline_page, "offline")
        self.none_page = Adw.StatusPage(icon_name="input-gaming-symbolic", title="No supported devices found")
        self.content_stack.add_named(self.none_page, "none")

        self.toasts = Adw.ToastOverlay(child=self.content_stack)
        content_view = Adw.ToolbarView(content=self.toasts)
        content_view.add_top_bar(self.content_header)
        self.content_page = Adw.NavigationPage(title="Famulus", child=content_view)

        self.split = Adw.NavigationSplitView(
            sidebar=sidebar_page, content=self.content_page, min_sidebar_width=260, max_sidebar_width=340
        )
        self.set_content(self.split)

        bp = Adw.Breakpoint.new(Adw.BreakpointCondition.parse("max-width: 640sp"))
        bp.add_setter(self.split, "collapsed", True)
        self.add_breakpoint(bp)

        self.rescan()
        GLib.timeout_add_seconds(POLL_SECONDS, self._poll)
        GLib.timeout_add_seconds(HOTPLUG_SECONDS, self._hotplug_check)

    # ---------------------------------------------------------------- utils

    def toast(self, text: str):
        self.toasts.add_toast(Adw.Toast(title=GLib.markup_escape_text(text), timeout=4))

    # ------------------------------------------------------------- discovery

    def rescan(self):
        if self._scanning:
            return
        self._scanning = True
        self.side_stack.set_visible_child_name("loading")
        self.service.call("discover", None, self._scanned, self._scan_failed)

    def _scan_failed(self, err):
        self._scanning = False
        self.side_stack.set_visible_child_name("list")
        self.toast(f"Device scan failed: {err}")

    def _scanned(self, result):
        problems = result["problems"]
        self._scanning = False
        self._hid_sig = result["signature"]
        devices = [DeviceSummary.from_wire(d) for d in result["devices"]]
        batteries = {d["uid"]: wire.battery_from_wire(d["battery"]) for d in result["devices"]}
        self.devices = devices
        self.rows.clear()
        self.listbox.remove_all()
        for d in devices:
            row = DeviceRow(d)
            row.update(batteries.get(d.uid))
            self.rows[d.uid] = row
            self.listbox.append(row)
        self.side_stack.set_visible_child_name("list")
        for p in problems:
            self.toast(p)

        if not devices:
            self.none_page.set_description(
                "Plug in a Logitech (HID++) or SteelSeries device.\n"
                "If one is connected, check that your user can access /dev/hidraw* "
                "(Solaar's and rivalcfg's udev rules)."
                + ("\n\n" + "\n".join(problems) if problems else "")
            )
            self.content_stack.set_visible_child_name("none")
            self.content_page.set_title("Famulus")
            return

        target = self.rows.get(self.selected_uid) or self.rows[devices[0].uid]
        self.listbox.select_row(target)

    def _hotplug_check(self):
        if self._hid_sig is None or self._scanning:
            return GLib.SOURCE_CONTINUE

        def changed(sig):
            if sig != self._hid_sig and not self._scanning:
                log.info("HID devices changed, rescanning")
                self.rescan()

        self.service.call("hid_signature", None, changed)
        return GLib.SOURCE_CONTINUE

    # ------------------------------------------------------------ selection

    def _row_selected(self, _lb, row: DeviceRow | None):
        if row is None:
            return
        self.selected_uid = row.device.uid
        self.split.set_show_content(True)
        self._load_selected()

    def _load_selected(self):
        row = self.rows.get(self.selected_uid)
        if row is None:
            return
        device = row.device
        self.content_page.set_title(device.name)
        self.content_stack.set_visible_child_name("loading")

        def done(snap):
            if self.selected_uid != device.uid:
                return  # user moved on
            device.online = snap["online"]
            row.update(wire.battery_from_wire(snap["battery"]))
            if not snap["online"]:
                self.offline_page.set_title(f"{device.name} is asleep")
                self.offline_page.set_description(
                    "It's paired, but not responding right now. Switch it on, or move it / press a "
                    "button to wake it. Famulus will pick it up automatically."
                )
                self.content_stack.set_visible_child_name("offline")
                return
            old = self.content_stack.get_child_by_name("device")
            page = DevicePage(self, device, snap)
            if old is not None:
                self.content_stack.remove(old)
            self.content_stack.add_named(page, "device")
            self.content_stack.set_visible_child_name("device")
            self.current = page

        def failed(err):
            self.toast(f"{device.name}: {err}")
            self.content_stack.set_visible_child_name("empty")

        self.service.call("snapshot", {"uid": device.uid}, done, failed)

    # --------------------------------------------------------------- polling

    def _poll(self):
        if self._scanning:
            return GLib.SOURCE_CONTINUE

        def done(result):
            for uid, st in result.items():
                row = self.rows.get(uid)
                if row is None:
                    continue
                batt = wire.battery_from_wire(st["battery"])
                row.device.online = st["online"]
                row.update(batt)
                if uid != self.selected_uid:
                    continue
                if st["was_online"] != st["online"]:
                    self._load_selected()  # woke up or fell asleep
                elif self.current is not None and self.current.device.uid == uid:
                    self.current.update_battery(batt)

        self.service.call("poll", None, done)
        return GLib.SOURCE_CONTINUE
