"""pm-sbx-toplevel against a fake Wayland compositor (a thread on a unix socket that speaks just the bits the tool uses).

Run: python -I -m unittest discover -s . -p "test_*.py"
"""

import contextlib
import importlib.machinery
import importlib.util
import io
import os
import socket
import struct
import tempfile
import threading
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
loader = importlib.machinery.SourceFileLoader("pm_sbx_toplevel", os.path.join(HERE, "pm-sbx-toplevel"))
spec = importlib.util.spec_from_loader("pm_sbx_toplevel", loader)
tool = importlib.util.module_from_spec(spec)
loader.exec_module(tool)


def string(text):
    raw = text.encode() + b"\0"
    return struct.pack("<I", len(raw)) + raw + b"\0" * (tool.pad(len(raw)) - len(raw))


def event(obj, opcode, payload=b""):
    return struct.pack("<II", obj, ((8 + len(payload)) << 16) | opcode) + payload


class FakeCompositor(threading.Thread):
    """One client at a time. windows: list of (app_id, title, [states]). `requests` collects (object, opcode) of handle requests."""

    def __init__(self, path, windows, with_manager=True):
        super().__init__(daemon=True)
        self.windows, self.with_manager, self.requests = windows, with_manager, []
        self.server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.server.bind(path)
        self.server.listen(1)

    def run(self):
        conn, _ = self.server.accept()
        buf, registry, manager = b"", None, None
        while True:
            try:
                chunk = conn.recv(4096)
            except OSError:
                return
            if not chunk:
                return
            buf += chunk
            while len(buf) >= 8:
                obj, word = struct.unpack_from("<II", buf)
                size, opcode = word >> 16, word & 0xFFFF
                if len(buf) < size:
                    break
                payload, buf = buf[8:size], buf[size:]
                if obj == 1 and opcode == 1:  # get_registry
                    (registry,) = struct.unpack("<I", payload)
                    globals_ = [(1, "wl_seat", 1)] + ([(2, tool.MANAGER, 3)] if self.with_manager else [])
                    for name, interface, version in globals_:
                        conn.sendall(event(registry, 0, struct.pack("<I", name) + string(interface) + struct.pack("<I", version)))
                elif obj == 1 and opcode == 0:  # sync
                    (callback,) = struct.unpack("<I", payload)
                    if manager is not None and not getattr(self, "sent", False):
                        self.sent = True
                        for index, (app_id, title, states) in enumerate(self.windows):
                            handle = 0xFF000000 + index
                            conn.sendall(event(manager, 0, struct.pack("<I", handle)))
                            conn.sendall(event(handle, 0, string(title)) + event(handle, 1, string(app_id)))
                            conn.sendall(event(handle, 4, struct.pack("<I", 4 * len(states)) + struct.pack("<%dI" % len(states), *states)))
                            conn.sendall(event(handle, 5))
                    conn.sendall(event(callback, 0, struct.pack("<I", 0)))
                elif obj == registry and opcode == 0:  # bind: name, interface, version, new id
                    (name,) = struct.unpack_from("<I", payload)
                    interface, at = tool.read_string(payload, 4)
                    (new_id,) = struct.unpack_from("<I", payload, at + 4)
                    if interface == tool.MANAGER:
                        manager = new_id
                elif obj >= 0xFF000000:
                    self.requests.append((obj - 0xFF000000, opcode, payload))


def run_tool(windows, argv, with_manager=True):
    with tempfile.TemporaryDirectory() as folder:
        fake = FakeCompositor(os.path.join(folder, "wayland-9"), windows, with_manager)
        fake.start()
        out = io.StringIO()
        with mock.patch.dict(os.environ, {"XDG_RUNTIME_DIR": folder, "WAYLAND_DISPLAY": "wayland-9"}), contextlib.redirect_stdout(out):
            code = tool.run(argv)
        fake.server.close()
        return code, out.getvalue(), fake.requests


WINDOWS = [("foot", "a terminal", []), ("thunar", "Files", [tool.STATE_ACTIVATED]), ("google-chrome", "Example", [tool.STATE_MINIMIZED])]


@unittest.skipUnless(hasattr(socket, "AF_UNIX"), "needs unix sockets (run in the Linux guest)")
class ToplevelTests(unittest.TestCase):
    def test_list_prints_every_window_with_its_state(self):
        code, out, _ = run_tool(WINDOWS, ["list"])
        self.assertEqual(code, 0)
        lines = [line for line in out.splitlines() if line]
        self.assertEqual(len(lines), 3)
        self.assertIn('"app_id": "thunar", "title": "Files", "active": true', lines[1])
        self.assertIn('"app_id": "google-chrome", "title": "Example", "active": false, "minimized": true', lines[2])

    def test_active_prints_the_active_window_or_exits_1(self):
        code, out, _ = run_tool(WINDOWS, ["active"])
        self.assertEqual((code, '"app_id": "thunar"' in out), (0, True))
        self.assertEqual(run_tool([("foot", "x", [])], ["active"])[0], 1)

    def test_focus_unminimises_then_activates_the_window_with_that_app_id(self):
        code, _, requests = run_tool(WINDOWS, ["focus", "google-chrome"])
        self.assertEqual(code, 0)
        self.assertEqual([(handle, opcode) for handle, opcode, _ in requests], [(2, 3), (2, 4)])

    def test_close_without_an_app_id_closes_the_active_window(self):
        code, _, requests = run_tool(WINDOWS, ["close"])
        self.assertEqual(code, 0)
        self.assertEqual([(handle, opcode) for handle, opcode, _ in requests], [(1, 5)])

    def test_no_such_window_exits_1_and_sends_nothing(self):
        code, _, requests = run_tool(WINDOWS, ["focus", "firefox"])
        self.assertEqual((code, requests), (1, []))

    def test_a_compositor_without_the_protocol_exits_3(self):
        self.assertEqual(run_tool(WINDOWS, ["list"], with_manager=False)[0], 3)

    def test_no_compositor_at_all_exits_3(self):
        with tempfile.TemporaryDirectory() as folder, mock.patch.dict(os.environ, {"XDG_RUNTIME_DIR": folder, "WAYLAND_DISPLAY": "wayland-9"}):
            self.assertEqual(tool.run(["list"]), 3)

    def test_bad_calls_exit_2(self):
        for argv in ([], ["nope"], ["focus"], ["close", "a b"], ["list", "foot"], ["focus", "a", "b"], ["focus", "../x"]):
            self.assertEqual(tool.run(argv), 2, argv)


if __name__ == "__main__":
    unittest.main()
