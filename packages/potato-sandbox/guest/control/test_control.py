#!/usr/bin/env python3
# Ported from Rakazo (https://github.com/elie222/rakazo), commit f48fa5c7, file infra/sandboxes/computer/control.py.
# Copyright 2026 Rakazo contributors. Licensed under the Apache License, Version 2.0;
# see packages/potato-sandbox/LICENSE-APACHE-2.0. Changed by Puppet Master: new unit tests written for the ported
# pm-sbx-control and pm-sbx-focus-or-launch (allowlist, argv building, config, auth, wrapper matching). No X server,
# no real subprocess: subprocess and capture are mocked. Not a copy of any upstream test file.
"""Run with: python -I -m unittest discover -s <this folder> -p "test_*.py"
"""

import hmac
import importlib.machinery
import io
import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import threading
import unittest
import urllib.error
import urllib.request
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))


def _load(module_name, filename):
    path = os.path.join(HERE, filename)
    loader = importlib.machinery.SourceFileLoader(module_name, path)
    spec = importlib.util.spec_from_loader(module_name, loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


control = _load("pm_sbx_control", "pm-sbx-control")
focus = _load("pm_sbx_focus_or_launch", "pm-sbx-focus-or-launch")

DISPLAY = ":99"
TOKEN = "t0k3n-for-tests-0123456789"
PROFILE = "/home/pm/.browser-profiles/chromium-bot-" + "a" * 32
FOCUS = "pm-sbx-focus-or-launch"
LAUNCH = ["env", f"DISPLAY={DISPLAY}", FOCUS]
PROFILE_ARG = f"PM_SBX_BROWSER_PROFILE={PROFILE}"


def settings_for(launchers=None, token=TOKEN, wrapper="/opt/pm-sbx/pm-sbx-focus-or-launch"):
    return control.Settings(
        token=token,
        port=0,
        default_display=DISPLAY,
        launchers=dict(control.DEFAULT_LAUNCHERS) if launchers is None else launchers,
        focus_wrapper=wrapper,
    )


def xdotool(*args):
    return ["env", f"DISPLAY={DISPLAY}", "xdotool", *args]


class XdotoolAllowlistTests(unittest.TestCase):
    def allowed(self, argv):
        return control.allowed_control_argv(argv, DISPLAY, control.DEFAULT_LAUNCHERS)

    def test_emitted_forms_are_allowed(self):
        cases = [
            xdotool("key", "--clearmodifiers", "ctrl+c"),
            xdotool("mousemove", "--", "10", "20"),
            xdotool("mousemove", "--", "-5", "0"),
            xdotool("mousemove", "--", "10", "20", "mousedown", "1"),
            xdotool("mousemove", "--", "10", "20", "click", "3"),
            xdotool("mousemove", "--", "10", "20", "click", "--repeat", "3", "5"),
            xdotool("mouseup", "1"),
            xdotool("mouseup", "3"),
            xdotool("type", "--clearmodifiers", "--", "hello world"),
            xdotool("click", "--repeat", "2", "4"),
            xdotool("click", "--repeat", "20", "7"),
        ]
        for argv in cases:
            with self.subTest(argv=argv):
                self.assertTrue(self.allowed(argv))

    def test_rejected_xdotool_forms(self):
        cases = [
            xdotool("key", "ctrl+c"),  # missing --clearmodifiers
            xdotool("key", "--clearmodifiers", ""),  # empty key
            xdotool("key", "--clearmodifiers", "ctrl", "extra"),
            xdotool("mousemove", "--", "1;ls", "2"),  # not an integer
            xdotool("mousemove", "--", "1", "2", "mousedown", "2"),  # button 2
            xdotool("mousemove", "--", "1", "2", "click", "9"),
            xdotool("mouseup", "2"),
            xdotool("type", "--clearmodifiers", "hello"),  # missing --
            xdotool("click", "--repeat", "0", "4"),  # repeat below range
            xdotool("click", "--repeat", "21", "4"),  # repeat above range
            xdotool("click", "--repeat", "+3", "4"),  # not plain digits
            xdotool("click", "--repeat", "2", "1"),  # left button is not a wheel
            xdotool("click", "1"),  # no --repeat
            xdotool("windowactivate", "1"),  # op not in the allowlist
            xdotool("getwindowname", "1"),
        ]
        for argv in cases:
            with self.subTest(argv=argv):
                self.assertFalse(self.allowed(argv))

    def test_integers_are_ascii_digits_only(self):
        # str.isdigit() is true for "²" (superscript two), but int() rejects it and xdotool would too.
        for value in ("²", "-²", "1²", "٣", "１"):  # also Arabic-Indic and fullwidth digits
            with self.subTest(value=value):
                self.assertFalse(control._is_int_string(value))
                self.assertFalse(self.allowed(xdotool("mousemove", "--", value, "5")))
                self.assertFalse(self.allowed(xdotool("mousemove", "--", "5", value)))
                self.assertFalse(self.allowed(xdotool("mousemove", "--", "5", "5", "click", "--repeat", value, "5")))
        for value in ("0", "7", "-5", "1234"):
            with self.subTest(value=value):
                self.assertTrue(control._is_int_string(value))
        for value in ("", "-", "+1", "1.5", " 1", "1\n"):
            with self.subTest(value=value):
                self.assertFalse(control._is_int_string(value))

    def test_xdotool_shape_is_checked_on_argv_not_on_strings(self):
        self.assertFalse(self.allowed("env DISPLAY=:99 xdotool mouseup 1"))
        self.assertFalse(self.allowed(["env", f"DISPLAY={DISPLAY}"]))
        self.assertFalse(self.allowed(["sh", f"DISPLAY={DISPLAY}", "xdotool", "mouseup", "1"]))
        self.assertFalse(self.allowed(["env", "DISPLAY=:1", "xdotool", "mouseup", "1"]))
        self.assertFalse(self.allowed(["env", DISPLAY, "xdotool", "mouseup", "1"]))
        self.assertFalse(self.allowed(["env", f"DISPLAY={DISPLAY}", "xdotool", "type", "--clearmodifiers", "--", "a\0b"]))
        self.assertFalse(self.allowed(["env", f"DISPLAY={DISPLAY}", "xdotool", "mouseup", 1]))
        self.assertFalse(self.allowed(xdotool("type", "--clearmodifiers", "--", "x" * (control.MAX_ARG_LEN + 1))))
        too_many = ["env", f"DISPLAY={DISPLAY}", "xdotool", "type", "--clearmodifiers", "--"]
        too_many += ["a"] * (control.MAX_ARGV - len(too_many) + 1)
        self.assertFalse(self.allowed(too_many))
        self.assertFalse(self.allowed(None))
        self.assertFalse(self.allowed(tuple(xdotool("mouseup", "1"))))


class LaunchAllowlistTests(unittest.TestCase):
    def allowed(self, argv, launchers=None):
        return control.allowed_control_argv(
            argv, DISPLAY, control.DEFAULT_LAUNCHERS if launchers is None else launchers
        )

    def test_named_launchers_with_and_without_one_argument(self):
        self.assertTrue(self.allowed(LAUNCH + ["chrome"]))
        self.assertTrue(self.allowed(LAUNCH + ["chrome", "https://example.com/"]))
        self.assertTrue(self.allowed(LAUNCH + ["terminal"]))
        self.assertTrue(self.allowed(LAUNCH + ["files", "/home/pm"]))
        self.assertTrue(self.allowed(LAUNCH + ["editor", "/home/pm/notes.txt"]))

    def test_unknown_names_and_raw_paths_are_refused(self):
        self.assertFalse(self.allowed(LAUNCH + ["sh"]))
        self.assertFalse(self.allowed(LAUNCH + ["/usr/bin/google-chrome"]))
        self.assertFalse(self.allowed(LAUNCH + ["browser-legacy"]))
        self.assertFalse(self.allowed(LAUNCH + ["Chrome"]))

    def test_arguments_that_look_like_flags_or_are_empty_are_refused(self):
        self.assertFalse(self.allowed(LAUNCH + ["chrome", "--remote-debugging-port=9222"]))
        self.assertFalse(self.allowed(LAUNCH + ["chrome", "--user-data-dir=/tmp/x"]))
        self.assertFalse(self.allowed(LAUNCH + ["chrome", ""]))
        self.assertFalse(self.allowed(LAUNCH + ["chrome", "a", "b"]))
        self.assertFalse(self.allowed(LAUNCH))

    def test_browser_profile_prefix_only_for_browser_launchers(self):
        self.assertTrue(self.allowed(["env", f"DISPLAY={DISPLAY}", PROFILE_ARG, FOCUS, "chrome", "https://x/"]))
        self.assertFalse(self.allowed(["env", f"DISPLAY={DISPLAY}", PROFILE_ARG, FOCUS, "terminal"]))
        self.assertFalse(self.allowed(["env", f"DISPLAY={DISPLAY}", PROFILE_ARG, "xdotool", "mouseup", "1"]))

    def test_browser_profile_path_must_match_the_bot_profile_shape(self):
        bad = [
            "/home/other/.browser-profiles/chromium-bot-" + "a" * 32,
            "/home/pm/.browser-profiles/chromium-bot-" + "a" * 31,
            "/home/pm/.browser-profiles/chromium-bot-" + "g" * 32,
            "/home/pm/.browser-profiles/chromium-bot-" + "a" * 32 + "/",
            "/home/pm/../../etc",
            "/home/pm/.browser-profiles/chromium-bot-" + "a" * 32 + " ",
        ]
        for profile in bad:
            with self.subTest(profile=profile):
                argv = ["env", f"DISPLAY={DISPLAY}", f"PM_SBX_BROWSER_PROFILE={profile}", FOCUS, "chrome"]
                self.assertFalse(self.allowed(argv))

    def test_other_commands_are_refused(self):
        self.assertFalse(self.allowed(["env", f"DISPLAY={DISPLAY}", "xdg-open", "https://x"]))
        self.assertFalse(self.allowed(["env", f"DISPLAY={DISPLAY}", "/bin/sh", "-c", "id"]))
        self.assertFalse(self.allowed(["env", f"DISPLAY={DISPLAY}", "xterm"]))


class BuildAndRunTests(unittest.TestCase):
    def test_chrome_launch_argv_has_no_shell_and_passes_profile_and_wait(self):
        settings = settings_for()
        argv = ["env", f"DISPLAY={DISPLAY}", PROFILE_ARG, FOCUS, "chrome", "https://example.com/"]
        command = control.build_launch_argv(argv, settings)
        self.assertEqual(
            command,
            [
                sys.executable, "-I", "/opt/pm-sbx/pm-sbx-focus-or-launch",
                "--wm-class", "google-chrome",
                "--profile", PROFILE,
                "--wait", "2.4",
                "--", "/usr/bin/google-chrome", "https://example.com/",
            ],
        )
        self.assertNotIn("sh", command)
        self.assertNotIn("-c", command)

    def test_terminal_launch_has_no_profile_or_wait(self):
        command = control.build_launch_argv(LAUNCH + ["terminal"], settings_for())
        self.assertEqual(
            command,
            [sys.executable, "-I", "/opt/pm-sbx/pm-sbx-focus-or-launch",
             "--wm-class", "xterm", "--", "/usr/bin/xterm"],
        )

    def test_child_env_pins_sandbox_display_rules(self):
        with mock.patch.dict(os.environ, {"WAYLAND_DISPLAY": "wayland-0", "DISPLAY": ":5"}, clear=False):
            env = control.child_env(DISPLAY)
        self.assertNotIn("WAYLAND_DISPLAY", env)
        self.assertEqual(env["DISPLAY"], DISPLAY)
        self.assertEqual(env["XDG_RUNTIME_DIR"], "/tmp/pm-runtime")
        self.assertEqual(env["GDK_BACKEND"], "x11")
        self.assertEqual(env["QT_QPA_PLATFORM"], "xcb")

    def test_xdotool_runs_as_argv_list_without_shell(self):
        completed = subprocess.CompletedProcess([], 0, b"", b"")
        with mock.patch.object(control.subprocess, "run", return_value=completed) as run:
            control.run_control_argv(xdotool("mouseup", "1"), DISPLAY, settings_for())
        args, kwargs = run.call_args
        self.assertEqual(args[0], xdotool("mouseup", "1"))
        self.assertNotIn("shell", kwargs)
        self.assertEqual(kwargs["env"]["DISPLAY"], DISPLAY)
        self.assertEqual(kwargs["timeout"], control.CONTROL_TIMEOUT_SEC)

    def test_launch_uses_the_wrapper_bound_and_fails_on_nonzero(self):
        ok = subprocess.CompletedProcess([], 0, b"", b"")
        bad = subprocess.CompletedProcess([], 3, b"", b"")
        settings = settings_for()
        argv = LAUNCH + ["editor"]
        with mock.patch.object(control.subprocess, "run", return_value=ok) as run:
            control.run_control_argv(argv, DISPLAY, settings)
        self.assertEqual(run.call_args.kwargs["timeout"], control.FOCUS_COMPLETION_SEC)
        self.assertEqual(run.call_args.args[0][-2:], ["--", "/usr/bin/mousepad"])
        with mock.patch.object(control.subprocess, "run", return_value=bad):
            with self.assertRaisesRegex(RuntimeError, "computer action failed"):
                control.run_control_argv(argv, DISPLAY, settings)

    def test_timeouts_become_action_errors(self):
        with mock.patch.object(
            control.subprocess, "run", side_effect=subprocess.TimeoutExpired("xdotool", 10)
        ):
            with self.assertRaisesRegex(RuntimeError, "timed out"):
                control.run_control_argv(xdotool("mouseup", "1"), DISPLAY, settings_for())


class ConfigTests(unittest.TestCase):
    def write_json(self, data):
        handle = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False, encoding="utf-8")
        with handle:
            if isinstance(data, str):
                handle.write(data)
            else:
                json.dump(data, handle)
        self.addCleanup(os.unlink, handle.name)
        return handle.name

    def test_defaults_when_no_file_is_configured(self):
        launchers = control.load_launchers("")
        self.assertEqual(set(launchers), {"chrome", "terminal", "files", "editor", "paint"})
        self.assertTrue(launchers["chrome"].browser_profile)
        self.assertFalse(launchers["terminal"].browser_profile)

    def test_json_file_replaces_the_allowlist(self):
        path = self.write_json({"launchers": {
            "notes": {"path": "/usr/bin/gedit", "wm_class": "gedit"},
            "web": {"path": "/usr/bin/firefox", "browser_profile": True},
        }})
        launchers = control.load_launchers(path)
        self.assertEqual(launchers["notes"], control.Launcher("/usr/bin/gedit", "gedit", False))
        self.assertEqual(launchers["web"], control.Launcher("/usr/bin/firefox", "firefox", True))
        self.assertNotIn("chrome", launchers)
        self.assertFalse(control.allowed_control_argv(LAUNCH + ["chrome"], DISPLAY, launchers))
        self.assertTrue(control.allowed_control_argv(LAUNCH + ["notes"], DISPLAY, launchers))

    def test_bad_launcher_files_stop_startup(self):
        bad_files = [
            "not json",
            {"other": {}},
            {"launchers": {}},
            {"launchers": {"Chrome": {"path": "/usr/bin/x"}}},
            {"launchers": {"chrome": {"path": "google-chrome"}}},  # relative path
            {"launchers": {"chrome": {"path": "/usr/bin/x", "wm_class": "-bad"}}},
            {"launchers": {"chrome": {"path": "/usr/bin/x", "browser_profile": "yes"}}},
            {"launchers": {"chrome": "/usr/bin/x"}},
        ]
        for data in bad_files:
            with self.subTest(data=data):
                with self.assertRaises(control.ConfigError):
                    control.load_launchers(self.write_json(data))
        with self.assertRaises(control.ConfigError):
            control.load_launchers(os.path.join(HERE, "does-not-exist.json"))

    def test_token_file_is_read_stripped_and_checked(self):
        path = self.write_json("  " + TOKEN + "\n")
        self.assertEqual(control.read_token_file(path), TOKEN)
        with self.assertRaises(control.ConfigError):
            control.read_token_file("")
        with self.assertRaises(control.ConfigError):
            control.read_token_file(os.path.join(HERE, "no-such-token-file"))
        with self.assertRaises(control.ConfigError):
            control.read_token_file(self.write_json("short"))
        with self.assertRaises(control.ConfigError):
            control.read_token_file(self.write_json("two words in this token value"))

    def test_port_and_display_validation(self):
        self.assertEqual(control.parse_port("47801"), 47801)
        for bad in ("0", "65536", "abc", ""):
            with self.subTest(port=bad):
                with self.assertRaises(control.ConfigError):
                    control.parse_port(bad)
        self.assertTrue(control.valid_display(":99"))
        self.assertTrue(control.valid_display(":0"))
        for bad in ("99", ":", "", ":99;ls", ":99 ", None, 99):
            with self.subTest(display=bad):
                self.assertFalse(control.valid_display(bad))
        self.assertEqual(control.DEFAULT_PORT, 47801)
        self.assertEqual(control.DEFAULT_DISPLAY, ":99")


class AuthTests(unittest.TestCase):
    def test_correct_bearer_token_is_accepted(self):
        self.assertTrue(control.authorized("Bearer " + TOKEN, TOKEN))

    def test_missing_wrong_or_malformed_headers_are_refused(self):
        self.assertFalse(control.authorized("", TOKEN))
        self.assertFalse(control.authorized("Bearer " + TOKEN[:-1], TOKEN))
        self.assertFalse(control.authorized("Bearer " + TOKEN + "x", TOKEN))
        self.assertFalse(control.authorized(TOKEN, TOKEN))  # no scheme
        self.assertFalse(control.authorized("Basic " + TOKEN, TOKEN))
        self.assertFalse(control.authorized("Bearer", TOKEN))
        self.assertFalse(control.authorized("bearer " + TOKEN, TOKEN))

    def test_empty_server_token_denies_everything(self):
        self.assertFalse(control.authorized("Bearer ", ""))
        self.assertFalse(control.authorized("Bearer x", ""))

    def test_non_ascii_header_is_refused_without_raising(self):
        self.assertFalse(control.authorized("Bearer ü", TOKEN))
        self.assertFalse(control.authorized("Bearer \udcff", TOKEN))

    def test_comparison_is_constant_time_compare_digest(self):
        with mock.patch.object(control.hmac, "compare_digest", wraps=hmac.compare_digest) as compare:
            control.authorized("Bearer " + TOKEN, TOKEN)
        compare.assert_called_once()


class CaptureHelperTests(unittest.TestCase):
    def test_png_dimensions_come_from_the_ihdr_chunk(self):
        header = control.PNG_SIGNATURE + b"\x00\x00\x00\x0dIHDR" + (1280).to_bytes(4, "big") + (800).to_bytes(4, "big")
        self.assertEqual(control.png_size(header + b"\x08\x02\x00\x00\x00"), (1280, 800))

    def test_non_png_output_is_a_capture_error(self):
        with self.assertRaisesRegex(RuntimeError, "screen capture failed"):
            control.png_size(b"GIF89a" + b"\x00" * 20)

    def test_display_lock_is_per_display(self):
        self.assertIs(control.display_lock(":99"), control.display_lock(":99"))

    def test_the_jpeg_call_never_gives_subprocess_both_input_and_stdin(self):
        # subprocess.run raises ValueError for input= together with stdin=; that once turned every screenshot into "internal error".
        def strict_run(argv, **kwargs):
            if "input" in kwargs and "stdin" in kwargs:
                raise ValueError("stdin and input arguments may not both be used.")
            return mock.Mock(returncode=0, stdout=control.JPEG_SOI + b"ok")

        with mock.patch.object(control.subprocess, "run", side_effect=strict_run):
            self.assertEqual(control.jpeg_from_png(b"png", 70), control.JPEG_SOI + b"ok")

    def test_a_picture_is_jpeg_at_the_first_quality_that_fits(self):
        seen = []

        def fake(png, quality):
            seen.append(quality)
            return control.JPEG_SOI + (b"y" * (control.IMAGE_BYTES_LIMIT + 1) if quality == 70 else b"z" * 10)

        with mock.patch.object(control, "jpeg_from_png", side_effect=fake):
            self.assertEqual(control.encode_picture(b"png"), ("image/jpeg", control.JPEG_SOI + b"z" * 10))
        self.assertEqual(seen, [70, 55])

    def test_a_picture_too_big_at_every_step_is_still_sent_not_dropped(self):
        big = control.JPEG_SOI + b"y" * (control.IMAGE_BYTES_LIMIT + 1)
        with mock.patch.object(control, "jpeg_from_png", return_value=big) as encode:
            mime, data = control.encode_picture(b"png")
        self.assertEqual((mime, data), ("image/jpeg", big))
        self.assertEqual([c.args[1] for c in encode.call_args_list], [70, 55, 40])

    def test_without_convert_the_png_is_sent_as_it_was(self):
        with mock.patch.object(control, "jpeg_from_png", return_value=None):
            self.assertEqual(control.encode_picture(b"\x89PNG-bytes"), ("image/png", b"\x89PNG-bytes"))
        self.assertIsNot(control.display_lock(":99"), control.display_lock(":98"))

    def test_plan_validates_every_step_before_running_any(self):
        settings = settings_for()
        body = {"steps": [
            {"argv": xdotool("mouseup", "1")},
            {"argv": xdotool("windowactivate", "1")},
        ]}
        with self.assertRaisesRegex(control.RequestError, "unsupported"):
            control.plan_steps(body, settings)

    def test_plan_clamps_waits_and_settle(self):
        settings = settings_for()
        display, planned, settle, observe = control.plan_steps(
            {"steps": [{"waitMs": 99999}], "settleMs": -4, "observe": False}, settings
        )
        self.assertEqual((display, planned, settle, observe), (DISPLAY, [("wait", 5000)], 0, False))
        with self.assertRaises(control.RequestError):
            control.plan_steps({"steps": [{"waitMs": "500"}]}, settings)
        with self.assertRaises(control.RequestError):
            control.plan_steps({"steps": [{"waitMs": True}]}, settings)


class ScreenSpeedTests(unittest.TestCase):
    """Computer mode's screen speed step: a fixed x11vnc command pair per mode, never taken from the request."""

    def test_plan_accepts_only_the_two_modes(self):
        settings = settings_for()
        _, planned, _, _ = control.plan_steps({"steps": [{"screen_speed": "fast"}, {"screen_speed": "normal"}]}, settings)
        self.assertEqual(planned, [("speed", "fast"), ("speed", "normal")])
        for bad in ("turbo", ["fast"], None, True):
            with self.subTest(bad=bad), self.assertRaisesRegex(control.RequestError, "invalid screen speed"):
                control.plan_steps({"steps": [{"screen_speed": bad}]}, settings)

    @staticmethod
    def fake_x11vnc(drop_first_command=False, queries_before_apply=0):
        """Stands in for x11vnc: one pending value per key. Optionally loses the first -R (busy), and applies a -R only
        after `queries_before_apply` -Q calls (no viewer yet: x11vnc picks remote commands up slowly)."""
        state = {"wait": 66, "defer": 66, "nap": 1}  # what x11vnc has applied
        sent, dropped, pending = [], [], {}  # pending: key -> (value, query count at which it applies)
        queries = [0]

        def run(argv, **kwargs):
            flag, value = argv[-2], argv[-1]
            if flag == "-R":
                sent.append(value)
                if drop_first_command and not dropped:
                    dropped.append(value)
                elif value == "nonap":
                    state["nap"] = 0
                elif value == "nap":
                    state["nap"] = 1
                else:
                    key, number = value.split(":")
                    due = pending.get(key, (0, queries[0] + queries_before_apply))[1]  # a resend keeps the slot's wait
                    pending[key] = (int(number), due)
                return subprocess.CompletedProcess(argv, 0, b">>> sending\n", b"")
            queries[0] += 1
            for key, (number, due) in list(pending.items()):
                if queries[0] >= due:
                    state[key] = number
                    del pending[key]
            # Real x11vnc 0.9.16 answers nap:0 to -Q nap whatever the setting is.
            shown = 0 if value == "nap" else state[value]
            return subprocess.CompletedProcess(argv, 0, f"ans={value}:{shown}\n".encode(), b"")

        return run, sent, state

    def test_run_sets_and_checks_the_fixed_remote_commands(self):
        settings = settings_for()
        run, sent, state = self.fake_x11vnc()
        with mock.patch.object(control.subprocess, "run", side_effect=run), mock.patch.object(control.time, "sleep"):
            control.run_desktop(settings, {"steps": [{"screen_speed": "fast"}], "observe": False})
            self.assertEqual((sent, state), (["wait:5", "defer:5", "nonap"], {"wait": 5, "defer": 5, "nap": 0}))
            sent.clear()
            control.run_desktop(settings, {"steps": [{"screen_speed": "normal"}], "observe": False})
        self.assertEqual((sent, state), (["wait:66", "defer:66", "nap"], {"wait": 66, "defer": 66, "nap": 1}))

    def test_normal_speed_sends_nap_without_reading_it_back(self):
        run, sent, state = self.fake_x11vnc()
        queries = []

        def spy(argv, **kwargs):
            if argv[-2] == "-Q":
                queries.append(argv[-1])
            return run(argv, **kwargs)

        with mock.patch.object(control.subprocess, "run", side_effect=spy), mock.patch.object(control.time, "sleep"):
            control.set_screen_speed("normal", DISPLAY)
        self.assertEqual(sent, ["wait:66", "defer:66", "nap"])
        self.assertNotIn("nap", queries)
        self.assertEqual(state, {"wait": 66, "defer": 66, "nap": 1})

    def test_a_lost_command_is_sent_again(self):
        run, sent, state = self.fake_x11vnc(drop_first_command=True)
        with mock.patch.object(control.subprocess, "run", side_effect=run), mock.patch.object(control.time, "sleep"):
            control.set_screen_speed("fast", DISPLAY)
        self.assertEqual(sent, ["wait:5", "wait:5", "defer:5", "nonap"])
        self.assertEqual(state, {"wait": 5, "defer": 5, "nap": 0})

    def test_a_slow_x11vnc_is_read_back_without_resending(self):
        run, sent, state = self.fake_x11vnc(queries_before_apply=8)
        with mock.patch.object(control.subprocess, "run", side_effect=run), mock.patch.object(control.time, "sleep"):
            control.set_screen_speed("fast", DISPLAY)
        self.assertEqual(sent, ["wait:5", "defer:5", "nonap"])
        self.assertEqual(state, {"wait": 5, "defer": 5, "nap": 0})

    def test_a_command_not_applied_within_the_window_is_an_error(self):
        run, sent, state = self.fake_x11vnc(queries_before_apply=40)
        with mock.patch.object(control.subprocess, "run", side_effect=run), mock.patch.object(control.time, "sleep"):
            with self.assertRaisesRegex(control.RequestError, "did not change speed"):
                control.set_screen_speed("fast", DISPLAY)

    def test_a_refused_or_ignored_command_is_an_error(self):
        settings = settings_for()
        failed = subprocess.CompletedProcess([], 1, b"", b"no x11vnc")
        with mock.patch.object(control.subprocess, "run", return_value=failed):
            with self.assertRaisesRegex(control.RequestError, "did not change speed"):
                control.run_desktop(settings, {"steps": [{"screen_speed": "fast"}], "observe": False})
        ignored = subprocess.CompletedProcess([], 0, b"ans=wait:66\n", b"")
        with mock.patch.object(control.subprocess, "run", return_value=ignored), mock.patch.object(control.time, "sleep"):
            with self.assertRaisesRegex(control.RequestError, "did not change speed"):
                control.set_screen_speed("fast", DISPLAY)


class FocusWrapperTests(unittest.TestCase):
    def test_wm_class_matches_whole_components_case_insensitively(self):
        self.assertTrue(focus.class_matches("google-chrome.Google-chrome", "google-chrome"))
        self.assertTrue(focus.class_matches("google-chrome.Google-chrome", "GOOGLE-CHROME"))
        self.assertFalse(focus.class_matches("google-chrome.Google-chrome", "chrome"))
        self.assertFalse(focus.class_matches("xterm-256color.XTerm", "xterm-256"))

    def test_default_wm_class_is_the_lowercase_basename(self):
        self.assertEqual(focus.default_wm_class("/usr/bin/XTerm"), "xterm")
        self.assertEqual(focus.default_wm_class("pcmanfm"), "pcmanfm")

    def test_first_matching_row_wins_and_bad_rows_are_skipped(self):
        listing = "\n".join([
            "0x01 0 100 other.Other host title",
            "garbage",
            "0x02 0 200 xterm.XTerm host first",
            "0x03 0 300 xterm.XTerm host second",
        ])
        self.assertEqual(focus.matching_window(listing, "xterm"), "0x02")
        self.assertEqual(focus.matching_window(listing, "missing"), "")

    def test_browser_profile_limits_the_match(self):
        listing = "\n".join([
            "0x10 0 1 google-chrome.Google-chrome host one",
            "0x11 0 2 google-chrome.Google-chrome host two",
        ])
        owners = {"1": "/home/pm/.browser-profiles/chromium-bot-" + "b" * 32,
                  "2": "/home/pm/.browser-profiles/chromium-bot-" + "c" * 32}
        with mock.patch.object(focus, "window_profile", side_effect=lambda pid: owners.get(pid)):
            # No window belongs to the requested profile, so nothing is raised.
            self.assertEqual(focus.matching_window(listing, "google-chrome", PROFILE), "")
            other = "/home/pm/.browser-profiles/chromium-bot-" + "c" * 32
            self.assertEqual(focus.matching_window(listing, "google-chrome", other), "0x11")
            self.assertEqual(focus.matching_window(listing, "google-chrome"), "0x10")

    def test_profile_is_read_from_user_data_dir_in_cmdline(self):
        raw = b"google-chrome\x00--user-data-dir=/home/pm/x\x00https://a/\x00"
        with mock.patch("builtins.open", mock.mock_open(read_data=raw)):
            self.assertEqual(focus.window_profile("123"), "/home/pm/x")
        raw = b"google-chrome\x00--user-data-dir\x00/home/pm/y\x00"
        with mock.patch("builtins.open", mock.mock_open(read_data=raw)):
            self.assertEqual(focus.window_profile("123"), "/home/pm/y")
        self.assertIsNone(focus.window_profile("not-a-pid"))

    def test_argument_parsing_keeps_launcher_arguments_after_dashes(self):
        options = focus.build_parser().parse_args(
            ["--wm-class", "xterm", "--wait", "1.5", "--", "/usr/bin/xterm", "-e", "htop"]
        )
        self.assertEqual((options.wm_class, options.wait, options.launcher, options.args),
                         ("xterm", 1.5, "/usr/bin/xterm", ["-e", "htop"]))

    def test_no_window_launches_with_profile_flag_and_arguments(self):
        with mock.patch.object(focus, "run_launcher", return_value=None) as launch, \
                mock.patch.object(focus.subprocess, "run",
                                  return_value=subprocess.CompletedProcess([], 0, "", "")):
            with self.assertRaises(SystemExit) as stop:
                focus.main(["--profile", PROFILE, "--", "/usr/bin/google-chrome", "https://x/"])
        self.assertEqual(stop.exception.code, 0)
        launch.assert_called_once_with(
            "/usr/bin/google-chrome", [f"--user-data-dir={PROFILE}", "https://x/"], 0.2
        )

    def test_existing_window_with_arguments_forwards_then_activates(self):
        listing = "0x20 0 9 xterm.XTerm host title\n"
        with mock.patch.object(focus, "run_launcher", return_value=0) as launch, \
                mock.patch.object(focus, "activate", side_effect=SystemExit(0)) as activate, \
                mock.patch.object(focus.subprocess, "run",
                                  return_value=subprocess.CompletedProcess([], 0, listing, "")):
            with self.assertRaises(SystemExit):
                focus.main(["--", "/usr/bin/xterm", "arg"])
        launch.assert_called_once_with("/usr/bin/xterm", ["arg"], 0.2)
        activate.assert_called_once_with("0x20")

    def test_existing_window_without_arguments_only_raises_it(self):
        listing = "0x20 0 9 xterm.XTerm host title\n"
        with mock.patch.object(focus, "run_launcher") as launch, \
                mock.patch.object(focus, "activate", side_effect=SystemExit(0)) as activate, \
                mock.patch.object(focus.subprocess, "run",
                                  return_value=subprocess.CompletedProcess([], 0, listing, "")):
            with self.assertRaises(SystemExit):
                focus.main(["--", "/usr/bin/xterm"])
        launch.assert_not_called()
        activate.assert_called_once_with("0x20")

    def test_missing_launcher_binary_exits_127(self):
        with mock.patch.object(focus.subprocess, "Popen", side_effect=FileNotFoundError(2, "missing")), \
                mock.patch.object(focus.subprocess, "run",
                                  return_value=subprocess.CompletedProcess([], 0, "", "")), \
                mock.patch.object(focus.sys, "stderr", io.StringIO()):
            with self.assertRaises(SystemExit) as stop:
                focus.main(["--", "/usr/bin/nope"])
        self.assertEqual(stop.exception.code, 127)

    def test_live_launcher_is_not_waited_out(self):
        child = mock.Mock()
        child.wait.side_effect = subprocess.TimeoutExpired("x", 0.2)
        with mock.patch.object(focus.subprocess, "Popen", return_value=child) as popen:
            self.assertIsNone(focus.run_launcher("/usr/bin/xterm", [], 0.2))
        self.assertTrue(popen.call_args.kwargs["start_new_session"])
        self.assertIs(popen.call_args.kwargs["stdin"], subprocess.DEVNULL)


class HttpTests(unittest.TestCase):
    """End to end over loopback with capture and run mocked (no X server)."""

    @classmethod
    def setUpClass(cls):
        cls.settings = settings_for()
        cls.server = control.ThreadingHTTPServer(("127.0.0.1", 0), control.make_handler(cls.settings))
        cls.port = cls.server.server_address[1]
        cls.thread = threading.Thread(target=cls.server.serve_forever, daemon=True)
        cls.thread.start()

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()

    def post(self, path, payload=None, auth=("Bearer " + TOKEN), raw=None):
        data = raw if raw is not None else json.dumps(payload or {}).encode("utf-8")
        headers = {"Content-Type": "application/json"}
        if auth is not None:
            headers["Authorization"] = auth
        request = urllib.request.Request(
            f"http://127.0.0.1:{self.port}{path}", data=data, headers=headers, method="POST"
        )
        try:
            with urllib.request.urlopen(request, timeout=10) as response:
                return response.status, json.loads(response.read() or b"{}")
        except urllib.error.HTTPError as error:
            with error:
                return error.code, json.loads(error.read() or b"{}")

    def test_missing_or_wrong_token_is_401_and_nothing_runs(self):
        with mock.patch.object(control, "run_control_argv") as run:
            self.assertEqual(self.post("/v1/desktop", {"steps": []}, auth=None)[0], 401)
            self.assertEqual(self.post("/v1/desktop", {"steps": []}, auth="Bearer nope")[0], 401)
            self.assertEqual(self.post("/v1/screenshot", {}, auth="Bearer nope")[0], 401)
        run.assert_not_called()

    def test_unknown_path_is_404(self):
        self.assertEqual(self.post("/v1/other", {})[0], 404)

    def test_disallowed_step_is_400_and_earlier_good_steps_do_not_run(self):
        with mock.patch.object(control, "run_control_argv") as run:
            status, body = self.post("/v1/desktop", {"steps": [
                {"argv": xdotool("mouseup", "1")},
                {"argv": ["sh", "-c", "id"]},
            ]})
        self.assertEqual(status, 400)
        self.assertEqual(body, {"error": "unsupported computer action"})
        run.assert_not_called()

    def test_malformed_bodies_are_400(self):
        self.assertEqual(self.post("/v1/desktop", raw=b"{nope")[0], 400)
        self.assertEqual(self.post("/v1/desktop", raw=b"[1,2]")[0], 400)
        self.assertEqual(self.post("/v1/desktop", {"display": ":99;ls"})[0], 400)

    def test_valid_actions_run_in_order_and_return_the_observation(self):
        observation = {"image": "AAAA", "mimeType": "image/png", "width": 1280, "height": 800}
        with mock.patch.object(control, "run_control_argv") as run, \
                mock.patch.object(control, "capture", return_value=observation) as capture:
            status, body = self.post("/v1/desktop", {
                "steps": [
                    {"argv": xdotool("mouseup", "1")},
                    {"waitMs": 10},
                    {"argv": LAUNCH + ["terminal"]},
                ],
                "settleMs": 0,
            })
        self.assertEqual(status, 200)
        self.assertEqual(body, {"completed": 3, "observation": observation})
        self.assertEqual(run.call_count, 2)
        self.assertEqual(run.call_args_list[0].args[0], xdotool("mouseup", "1"))
        self.assertEqual(run.call_args_list[1].args[0], LAUNCH + ["terminal"])
        capture.assert_called_once_with(DISPLAY)

    def test_observe_false_skips_capture(self):
        with mock.patch.object(control, "run_control_argv"), \
                mock.patch.object(control, "capture") as capture:
            status, body = self.post("/v1/desktop", {"steps": [], "observe": False})
        self.assertEqual((status, body), (200, {"completed": 0}))
        capture.assert_not_called()

    def test_screenshot_endpoint_returns_an_observation(self):
        observation = {"image": "AAAA", "mimeType": "image/png", "width": 2, "height": 2}
        with mock.patch.object(control, "capture", return_value=observation):
            status, body = self.post("/v1/screenshot", {"display": DISPLAY})
        self.assertEqual((status, body), (200, {"observation": observation}))
        self.assertEqual(self.post("/v1/screenshot", {"display": "bad"})[0], 400)

    def test_action_failures_are_500_with_the_fixed_message(self):
        with mock.patch.object(control, "run_control_argv", side_effect=RuntimeError("computer action failed")):
            status, body = self.post("/v1/desktop", {"steps": [{"argv": xdotool("mouseup", "1")}]})
        self.assertEqual((status, body), (500, {"error": "computer action failed"}))


# ---- Panacea (labwc): the Wayland forms ----

WLF = ["env", "PM_SBX_WAYLAND=1"]
WL_LAUNCHERS = {
    "terminal": control.Launcher("/usr/bin/foot", "foot", False),
    "browser": control.Launcher("/usr/bin/firefox", "firefox", False),
}


def wayland_settings(sock=""):
    base = settings_for(launchers=WL_LAUNCHERS)
    return control.dataclasses.replace(base, wayland=True, wl_ctl_sock=sock)


class WaylandAllowlistTests(unittest.TestCase):
    def allowed(self, argv):
        return control.allowed_control_argv(argv, DISPLAY, WL_LAUNCHERS, wayland=True)

    def test_emitted_forms_are_allowed(self):
        for tail in [
            ["pm-sbx-pointer", "move", "10", "20"],
            ["pm-sbx-pointer", "click", "10", "20", "1"],
            ["pm-sbx-pointer", "click", "10", "20", "2"],
            ["pm-sbx-pointer", "click", "10", "20", "3"],
            ["pm-sbx-pointer", "click", "10", "20", "1", "2"],
            ["pm-sbx-pointer", "drag", "1", "2", "30", "40"],
            ["pm-sbx-pointer", "scroll", "10", "20", "up", "3"],
            ["pm-sbx-pointer", "scroll", "10", "20", "right", "20"],
            ["wtype", "--", "hello world"],
            ["wtype", "--", "-rf"],
            ["wtype", "-k", "Return"],
            ["wtype", "-M", "ctrl", "-M", "shift", "-k", "t", "-m", "shift", "-m", "ctrl"],
            ["wtype", "-M", "logo", "-k", "a", "-m", "logo"],
            ["pm-sbx-focus-or-launch", "terminal"],
            ["pm-sbx-focus-or-launch", "browser", "https://example.com"],
        ]:
            self.assertTrue(self.allowed(WLF + tail), tail)

    def test_everything_else_is_refused(self):
        for tail in [
            ["xdotool", "key", "--clearmodifiers", "a"],
            ["swaymsg", "exec", "foot"],
            ["pm-sbx-toplevel", "close"],
            ["sh", "-c", "id"],
            ["/usr/bin/foot"],
            ["pm-sbx-pointer", "move", "10"],
            ["pm-sbx-pointer", "move", "-1", "20"],
            ["pm-sbx-pointer", "move", "10", "99999"],
            ["pm-sbx-pointer", "click", "10", "20", "4"],
            ["pm-sbx-pointer", "click", "10", "20", "1", "3"],
            ["pm-sbx-pointer", "scroll", "10", "20", "up", "21"],
            ["pm-sbx-pointer", "scroll", "10", "20", "sideways", "1"],
            ["pm-sbx-pointer", "press", "10", "20"],
            ["wtype", "--"],
            ["wtype", "--", ""],
            ["wtype", "-s", "100"],
            ["wtype", "-M", "hyper", "-k", "a", "-m", "hyper"],
            ["wtype", "-M", "ctrl", "-k", "a"],
            ["wtype", "-M", "ctrl", "-k", "a", "-m", "alt"],
            ["wtype", "-M", "ctrl", "-M", "ctrl", "-k", "a", "-m", "ctrl", "-m", "ctrl"],
            ["wtype", "-M", "ctrl", "-M", "alt", "-k", "a", "-m", "ctrl", "-m", "alt"],  # released in the wrong order
            ["wtype", "-k", "a;b"],
            ["wtype", "-k", "Return", "-k", "Tab"],
            ["pm-sbx-focus-or-launch", "chrome"],
            ["pm-sbx-focus-or-launch", "/usr/bin/foot"],
            ["pm-sbx-focus-or-launch", "terminal", "-e"],
            ["pm-sbx-focus-or-launch", "terminal", ""],
            ["pm-sbx-focus-or-launch", "terminal", "a", "b"],
        ]:
            self.assertFalse(self.allowed(WLF + tail), tail)

    def test_the_two_kinds_of_computer_never_take_each_others_forms(self):
        self.assertFalse(control.allowed_control_argv(xdotool("key", "--clearmodifiers", "a"), DISPLAY, WL_LAUNCHERS, wayland=True))
        self.assertFalse(control.allowed_control_argv(WLF + ["wtype", "--", "a"], DISPLAY, control.DEFAULT_LAUNCHERS))
        self.assertFalse(control.allowed_control_argv(["env", f"DISPLAY={DISPLAY}", "wtype", "--", "a"], DISPLAY, WL_LAUNCHERS, wayland=True))

    def test_an_unlisted_binary_is_refused_with_the_apps_it_has(self):
        settings = wayland_settings()
        body = {"steps": [{"argv": WLF + ["pm-sbx-focus-or-launch", "paint"]}]}
        with self.assertRaisesRegex(control.RequestError, "browser, terminal"):
            control.plan_steps(body, settings)
        body = {"steps": [{"argv": WLF + ["sh", "-c", "id"]}]}
        with self.assertRaisesRegex(control.RequestError, "unsupported computer action"):
            control.plan_steps(body, settings)

    def test_screen_speed_is_a_quiet_no_op_on_panacea(self):
        _, planned, _, _ = control.plan_steps({"steps": [{"screen_speed": "fast"}]}, wayland_settings())
        self.assertEqual(planned, [])


class WaylandRunTests(unittest.TestCase):
    def test_keys_and_text_run_wtype_as_an_argv_list_in_the_wayland_env(self):
        completed = subprocess.CompletedProcess([], 0, b"", b"")
        with mock.patch.object(control.subprocess, "run", return_value=completed) as run:
            control.run_control_argv(WLF + ["wtype", "-M", "ctrl", "-k", "c", "-m", "ctrl"], DISPLAY, wayland_settings())
        args, kwargs = run.call_args
        self.assertEqual(args[0], ["wtype", "-M", "ctrl", "-k", "c", "-m", "ctrl"])
        self.assertNotIn("shell", kwargs)
        self.assertNotIn("DISPLAY", kwargs["env"])
        self.assertEqual(kwargs["env"]["XDG_RUNTIME_DIR"], "/tmp/pm-runtime")
        self.assertEqual(kwargs["env"]["GDK_BACKEND"], "wayland")

    def test_a_launch_goes_through_the_wrapper_in_wayland_mode(self):
        completed = subprocess.CompletedProcess([], 0, b"", b"")
        with mock.patch.object(control.subprocess, "run", return_value=completed) as run:
            control.run_control_argv(WLF + ["pm-sbx-focus-or-launch", "browser", "https://example.com"], DISPLAY, wayland_settings())
        command = run.call_args.args[0]
        self.assertEqual(command[-6:], ["--wayland", "--wm-class", "firefox", "--", "/usr/bin/firefox", "https://example.com"])
        self.assertEqual(run.call_args.kwargs["timeout"], control.FOCUS_COMPLETION_SEC)

    def test_a_failing_wtype_is_an_action_error(self):
        with mock.patch.object(control.subprocess, "run", return_value=subprocess.CompletedProcess([], 1, b"", b"")):
            with self.assertRaisesRegex(RuntimeError, "computer action failed"):
                control.run_control_argv(WLF + ["wtype", "--", "x"], DISPLAY, wayland_settings())

    def test_pointer_events_for_each_form(self):
        events, end = control.pointer_events(["click", "10", "20", "3"])
        self.assertEqual([e[0] for e in events], [0, 4, 0])
        self.assertEqual(end, (10, 20))
        events, end = control.pointer_events(["click", "10", "20", "1", "2"])
        self.assertEqual([e[0] for e in events], [0, 1, 0, 1, 0])
        self.assertEqual(end, (10, 20))
        events, end = control.pointer_events(["scroll", "5", "6", "down", "2"])
        self.assertEqual([e[0] for e in events], [0, 16, 0, 16, 0])
        events, end = control.pointer_events(["scroll", "5", "6", "left", "1"])
        self.assertEqual([e[0] for e in events], [0, 32, 0])
        events, end = control.pointer_events(["drag", "0", "0", "80", "40"])
        masks = [e[0] for e in events]
        self.assertEqual(masks[0], 0)
        self.assertEqual(masks[1:-1], [1] * 9, "pressed, then moved with the button held")
        self.assertEqual(masks[-1], 0, "released at the end")
        self.assertEqual(events[-1][1:3], (80, 40))
        self.assertEqual(end, (80, 40))
        events, end = control.pointer_events(["move", "7", "8"])
        self.assertEqual(events, [(0, 7, 8, 0.03)])


@unittest.skipUnless(hasattr(__import__("socket"), "AF_UNIX"), "no unix sockets on this system (they run in the guest)")
class RfbPointerTests(unittest.TestCase):
    """The pointer goes through a real unix socket to a tiny RFB server (what wayvnc says without a password)."""

    def serve(self, security=(1,), result=b"\0\0\0\0"):
        import socket
        folder = tempfile.mkdtemp()
        path = os.path.join(folder, "ctl.vnc")
        listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        listener.bind(path)
        listener.listen(1)
        got = []

        def run():
            conn, _ = listener.accept()
            with conn:
                conn.sendall(b"RFB 003.008\n")
                conn.recv(12)
                conn.sendall(bytes([len(security), *security]))
                if 1 in security:
                    conn.recv(1)
                    conn.sendall(result)
                    conn.recv(1)
                    name = b"WayVNC"
                    conn.sendall((1280).to_bytes(2, "big") + (800).to_bytes(2, "big") + bytes(16) + len(name).to_bytes(4, "big") + name)
                data = b""
                conn.settimeout(2)
                try:
                    while True:
                        chunk = conn.recv(64)
                        if not chunk:
                            break
                        data += chunk
                except OSError:
                    pass
                got.append(data)
            listener.close()

        thread = threading.Thread(target=run, daemon=True)
        thread.start()
        return path, thread, got

    def test_events_arrive_as_rfb_pointer_messages_clamped_to_the_screen(self):
        path, thread, got = self.serve()
        control.rfb_pointer(path, [(0, 10, 20, 0), (1, 5000, 5000, 0), (0, 10, 20, 0)])
        thread.join(5)
        data = got[0]
        self.assertEqual(len(data), 18)
        self.assertEqual(data[:6], bytes([5, 0, 0, 10, 0, 20]))
        self.assertEqual(data[6:12], bytes([5, 1]) + (1279).to_bytes(2, "big") + (799).to_bytes(2, "big"))

    def test_a_screen_that_asks_for_a_login_or_is_missing_is_an_action_error(self):
        path, thread, _ = self.serve(security=(2,))
        with self.assertRaisesRegex(RuntimeError, "computer action failed"):
            control.rfb_pointer(path, [(0, 1, 1, 0)])
        thread.join(5)
        with self.assertRaisesRegex(RuntimeError, "computer action failed"):
            control.rfb_pointer(os.path.join(tempfile.mkdtemp(), "nothing.vnc"), [(0, 1, 1, 0)])

    def test_a_pointer_step_remembers_where_it_put_the_pointer(self):
        control.WL_LAST_POINTER.clear()
        with mock.patch.object(control, "rfb_pointer") as send:
            control.run_control_argv(WLF + ["pm-sbx-pointer", "click", "30", "40", "1"], DISPLAY, wayland_settings("/x/ctl.vnc"))
        self.assertEqual(send.call_args.args[0], "/x/ctl.vnc")
        self.assertEqual(control.WL_LAST_POINTER, {"x": 30, "y": 40})
        control.WL_LAST_POINTER.clear()


class WaylandCaptureTests(unittest.TestCase):
    ACTIVE = json.dumps({"app_id": "foot", "title": "foot", "active": True, "minimized": False, "maximized": False})

    def png(self):
        return b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR" + (160).to_bytes(4, "big") + (100).to_bytes(4, "big") + b"\x08\x02\x00\x00\x00"

    def run_capture(self, active=None, code=0):
        def fake(argv, **kwargs):
            if argv[0] == "grim":
                return subprocess.CompletedProcess(argv, 0, self.png(), b"")
            return subprocess.CompletedProcess(argv, code, (self.ACTIVE if active is None else active).encode(), b"")

        with mock.patch.object(control.subprocess, "run", side_effect=fake) as run, mock.patch.object(control, "jpeg_from_png", return_value=None):
            observation = control.capture_wayland()
        return observation, run

    def test_the_picture_comes_from_grim_and_the_window_from_the_toplevel_tool(self):
        control.WL_LAST_POINTER.clear()
        control.WL_LAST_POINTER.update(x=12, y=34)
        observation, run = self.run_capture()
        self.assertEqual(run.call_args_list[0].args[0][:3], ["grim", "-l", "3"])
        self.assertEqual((observation["width"], observation["height"]), (160, 100))
        self.assertEqual(observation["cursor"], {"x": 12, "y": 34})
        self.assertEqual(observation["activeWindow"], {"id": "foot", "title": "foot"})
        self.assertEqual(run.call_args_list[1].args[0][-2:], [control.TOPLEVEL, "active"])
        control.WL_LAST_POINTER.clear()

    def test_no_focused_window_and_no_pointer_are_just_left_out(self):
        control.WL_LAST_POINTER.clear()
        observation, _ = self.run_capture(active="", code=1)
        self.assertNotIn("activeWindow", observation)
        self.assertNotIn("cursor", observation)

    def test_a_failing_grim_is_a_capture_error(self):
        with mock.patch.object(control.subprocess, "run", return_value=subprocess.CompletedProcess([], 1, b"", b"")):
            with self.assertRaisesRegex(RuntimeError, "screen capture failed"):
                control.capture_wayland()

    def test_the_settings_read_the_panacea_switch_from_the_environment(self):
        with tempfile.TemporaryDirectory() as folder:
            token = os.path.join(folder, "t")
            with open(token, "w", encoding="utf-8") as handle:
                handle.write("x" * 32)
            os.chmod(token, 0o600)
            base = {"PM_SBX_CONTROL_TOKEN_FILE": token}
            self.assertFalse(control.load_settings(base).wayland)
            on = control.load_settings({**base, "PM_SBX_WAYLAND": "1", "PM_SBX_WL_CTL_SOCK": "/s/ctl.vnc"})
            self.assertTrue(on.wayland)
            self.assertEqual(on.wl_ctl_sock, "/s/ctl.vnc")


class WaylandFocusWrapperTests(unittest.TestCase):
    def reply(self, ok):
        return subprocess.CompletedProcess([], 0 if ok else 1, b"", b"")

    def test_a_window_with_the_app_id_is_focused_and_nothing_is_started(self):
        with mock.patch.object(focus.subprocess, "run", return_value=self.reply(True)) as run, mock.patch.object(focus, "run_launcher") as launch:
            with self.assertRaises(SystemExit) as stop:
                focus.main(["--wayland", "--wm-class", "foot", "--", "/usr/bin/foot"])
        self.assertEqual(stop.exception.code, 0)
        self.assertEqual(run.call_args.args[0][-2:], ["focus", "foot"])
        self.assertTrue(run.call_args.args[0][2].endswith("pm-sbx-toplevel"))
        launch.assert_not_called()

    def test_no_window_starts_the_launcher_with_its_arguments(self):
        with mock.patch.object(focus.subprocess, "run", return_value=self.reply(False)), mock.patch.object(focus, "run_launcher", return_value=None) as launch:
            with self.assertRaises(SystemExit) as stop:
                focus.main(["--wayland", "--wm-class", "firefox", "--", "/usr/bin/firefox", "https://x/"])
        self.assertEqual(stop.exception.code, 0)
        launch.assert_called_once_with("/usr/bin/firefox", ["https://x/"], 0.2)

    def test_a_window_plus_an_argument_forwards_the_argument_first(self):
        with mock.patch.object(focus.subprocess, "run", return_value=self.reply(True)), mock.patch.object(focus, "run_launcher", return_value=0) as launch:
            with self.assertRaises(SystemExit):
                focus.main(["--wayland", "--wm-class", "firefox", "--", "/usr/bin/firefox", "https://x/"])
        launch.assert_called_once_with("/usr/bin/firefox", ["https://x/"], 0.2)

    def test_a_missing_launcher_exits_127(self):
        with mock.patch.object(focus.subprocess, "run", return_value=self.reply(False)), mock.patch.object(focus, "run_launcher", side_effect=FileNotFoundError(2, "no")):
            with self.assertRaises(SystemExit) as stop:
                focus.main(["--wayland", "--", "/usr/bin/nothing"])
        self.assertEqual(stop.exception.code, 127)

    def test_a_dead_compositor_counts_as_no_window(self):
        with mock.patch.object(focus.subprocess, "run", side_effect=FileNotFoundError()):
            self.assertFalse(focus.wayland_focus("foot"))


if __name__ == "__main__":
    unittest.main()
