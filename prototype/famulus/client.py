# SPDX-License-Identifier: GPL-3.0-or-later
"""UI-side proxy for the device service subprocess."""

from __future__ import annotations

import itertools
import json
import logging
import os
import subprocess
import sys
import threading
from typing import Any, Callable

from gi.repository import GLib

log = logging.getLogger(__name__)


class ServiceError(Exception):
    pass


class ServiceClient:
    def __init__(self, demo: bool = False, debug: bool = False):
        self._args = [sys.executable, "-m", "famulus.service"]
        if demo:
            self._args.append("--demo")
        if debug:
            self._args.append("--debug")
        self._ids = itertools.count(1)
        self._pending: dict[int, tuple[Callable | None, Callable | None]] = {}
        self._lock = threading.Lock()
        self._proc: subprocess.Popen | None = None
        self._start()

    def _start(self):
        # Make sure the child can import this package even when not installed.
        pkg_root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
        env = dict(os.environ)
        env["PYTHONPATH"] = os.pathsep.join(p for p in (pkg_root, env.get("PYTHONPATH")) if p)
        self._proc = subprocess.Popen(
            self._args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1, env=env
        )
        threading.Thread(target=self._reader, args=(self._proc,), daemon=True, name="famulus-rpc").start()

    def _reader(self, proc: subprocess.Popen):
        for line in proc.stdout:
            try:
                msg = json.loads(line)
            except json.JSONDecodeError:
                continue
            with self._lock:
                cbs = self._pending.pop(msg.get("id"), None)
            if not cbs:
                continue
            on_done, on_error = cbs
            if "error" in msg:
                if on_error:
                    GLib.idle_add(_once(on_error, ServiceError(msg["error"])))
            elif on_done:
                GLib.idle_add(_once(on_done, msg.get("result")))
        # process exited: fail everything still waiting
        with self._lock:
            pending, self._pending = self._pending, {}
        log.warning("device service exited (code %s)", proc.wait())
        for _on_done, on_error in pending.values():
            if on_error:
                GLib.idle_add(_once(on_error, ServiceError("device service stopped")))

    def call(
        self,
        method: str,
        params: dict[str, Any] | None = None,
        on_done: Callable[[Any], None] | None = None,
        on_error: Callable[[Exception], None] | None = None,
    ) -> None:
        if self._proc is None or self._proc.poll() is not None:
            log.info("(re)starting device service")
            self._start()
        rid = next(self._ids)
        with self._lock:
            self._pending[rid] = (on_done, on_error)
        try:
            self._proc.stdin.write(json.dumps({"id": rid, "method": method, "params": params or {}}) + "\n")
            self._proc.stdin.flush()
        except (BrokenPipeError, OSError) as e:
            with self._lock:
                self._pending.pop(rid, None)
            if on_error:
                GLib.idle_add(_once(on_error, ServiceError(str(e))))

    def close(self):
        if self._proc and self._proc.poll() is None:
            self._proc.stdin.close()
            try:
                self._proc.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self._proc.kill()


def _once(cb, arg):
    def f():
        cb(arg)
        return GLib.SOURCE_REMOVE

    return f
