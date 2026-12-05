# SPDX-License-Identifier: GPL-3.0-or-later
from __future__ import annotations

import argparse
import logging
import sys


def main(argv=None) -> int:
    p = argparse.ArgumentParser(prog="famulus", description="Configure gaming peripherals across brands")
    p.add_argument("--demo", action="store_true", help="use fake devices instead of real hardware")
    p.add_argument("-d", "--debug", action="store_true", help="verbose logging")
    args, gtk_args = p.parse_known_args(argv)

    logging.basicConfig(
        level=logging.DEBUG if args.debug else logging.INFO,
        format="%(levelname)s %(name)s: %(message)s",
    )
    if not args.debug:  # Solaar is chatty
        for noisy in ("logitech_receiver", "solaar", "hidapi"):
            logging.getLogger(noisy).setLevel(logging.CRITICAL)

    import gi

    gi.require_version("Gtk", "4.0")
    gi.require_version("Adw", "1")
    from gi.repository import Adw

    from .client import ServiceClient
    from .ui.window import FamulusWindow

    app = Adw.Application(application_id="dev.famulus.Famulus")
    service: ServiceClient | None = None

    def activate(app):
        nonlocal service
        if service is None:
            service = ServiceClient(demo=args.demo, debug=args.debug)
        win = app.get_active_window() or FamulusWindow(app, service)
        win.present()

    app.connect("activate", activate)
    try:
        return app.run([sys.argv[0], *gtk_args])
    finally:
        if service is not None:
            service.close()


if __name__ == "__main__":
    sys.exit(main())
