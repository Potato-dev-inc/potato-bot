"""Contract checks for the Panacea session files: labwc on a headless output, two wayvnc on private unix sockets, a token-gated
websockify in front of each. Run without a distro: the secret-handling function is cut out of the script and run in bash against a
temp folder; the rest is pinned by reading the scripts. The real thing is proved by the app's live run (PM_SBX_LIVE=1).

Run: python -I -m unittest discover -s . -p "test_*.py"
"""

import os
import re
import shutil
import subprocess
import tempfile
import unittest

from test_start_desktop import BASH, BOOT, START, function_text, read

HERE = os.path.dirname(os.path.abspath(__file__))
WAYLAND = os.path.join(HERE, "pm-sbx-start-wayland.sh")
HYPRCTL = os.path.join(HERE, "pm-sbx-hyprctl")


class PanaceaStartTests(unittest.TestCase):
    def test_the_x11_script_hands_panacea_to_its_own_file_and_nothing_else_changes(self):
        text = read(START)
        self.assertIn("fluxbox|xfce4|cinnamon|panacea", text)
        tail = text[text.index('if [ "$SESSION" = panacea ]'):]
        self.assertIn('. "$WAYLAND_LIB"', tail)
        self.assertIn("wl_do_start", tail)
        # the X11 path is still the last thing in the file
        self.assertTrue(text.rstrip().endswith("status) do_status ;;\nesac"))

    def test_neither_wayvnc_has_a_password_or_a_tcp_address(self):
        code = read(WAYLAND)
        body = function_text(code, "start_wayvnc")
        self.assertIn("enable_auth=false", body)
        self.assertIn('"unix:$sock"', body)
        self.assertIn("-f 60", body)
        self.assertIsNone(re.search(r"wayvnc[^\n]*(127\.0\.0\.1|0\.0\.0\.0|\bws:)", code.replace("wayvnc-", "")), "no wayvnc is given a TCP address")
        self.assertIn('start_wayvnc wayvnc-view "$WL_VIEW_SOCK" "-d"', code, "the view-only server drops all remote input")
        self.assertIn('start_wayvnc wayvnc-ctl "$WL_CTL_SOCK" ""', code)
        self.assertIn("refuse_wayvnc_tcp", function_text(code, "wl_start"))
        self.assertIn("chmod 700", function_text(code, "wl_start"), "the socket folder is private")

    def test_each_websockify_has_one_target_a_token_file_and_loopback_only(self):
        code = read(WAYLAND)
        body = function_text(code, "start_websockify")
        for needle in ('"--unix-target=$sock"', "--token-plugin=TokenFile", '"--token-source=$tokens"', '"127.0.0.1:$port"'):
            self.assertIn(needle, body)
        self.assertNotIn("--web", body, "the app serves the viewer, the guest serves nothing")
        self.assertIn(">/dev/null 2>&1", body, "the request line holds the token, so nothing is logged")
        self.assertIn("require_loopback", body)
        start = function_text(code, "wl_start")
        self.assertIn('ws-ctl "$NOVNC_PORT" "$WL_CTL_SOCK" "$VNCDIR/tok.ctl"', start)
        self.assertIn('ws-view "$WL_VIEW_PORT" "$WL_VIEW_SOCK" "$VNCDIR/tok.view"', start)
        self.assertNotIn("6081", code, "a lab session uses 6081")

    def test_ready_means_our_own_process_holds_the_port(self):
        code = read(WAYLAND)
        self.assertIn("require_owner", function_text(code, "start_websockify"))
        self.assertIn('require_owner "$CONTROL_PORT"', function_text(code, "wl_do_start"))
        owns = function_text(code, "owns_port")
        self.assertIn('pid=$pid,', owns)
        self.assertIn('$4 == want', owns)
        # a script that is not ours must refuse
        self.assertIn("REFUSING", function_text(code, "require_owner"))

    def test_the_labwc_session_cuts_wslg_and_binds_keys_only(self):
        code = read(WAYLAND)
        env = function_text(code, "wl_env")
        self.assertIn("unset DISPLAY WAYLAND_DISPLAY", env)
        self.assertIn("WLR_BACKENDS=headless", env)
        self.assertIn("WLR_RENDERER=pixman", env)
        self.assertIn("XDG_RUNTIME_DIR=/tmp/pm-runtime", env)
        self.assertIn("SAL_USE_VCL_PLUGIN=gtk3", env, "LibreOffice must be told to use GTK: there is no X server")
        config = function_text(code, "write_labwc_config")
        self.assertIsNone(re.search(r'<mousebind|button="', config), "the mouse is labwc's default one, no extra binds")
        for key in ("F1", "F2", "F3", "F4", "F6", "F7", "F8", "F9", "$m-q", "A-Tab", "W A"):
            self.assertIn(key, config)
        self.assertIn("wl-paste --type text --watch cliphist store", config)
        self.assertIn("<serverDecoration>yes</serverDecoration>", config, "every window gets a title bar, also foot (csd none)")
        self.assertIn("icon:max,close", config, "maximise and close, no minimise (nothing would bring a minimised window back)")
        self.assertIn(r'<keybind key=\"$m-e\"><action name=\"Execute\" command=\"$pill files\"/>', config, "Win+E is Panacea's own Files page")
        self.assertNotIn("Iconify", config, "no minimise in the window menu either")
        self.assertIn("pipewire-pulse", function_text(code, "start_labwc"))
        self.assertIn("dbus-run-session", function_text(code, "start_labwc"))

    def test_close_is_f9_alt_q_and_win_q_and_never_alt_f4(self):
        code = read(WAYLAND)
        config = function_text(code, "write_labwc_config")
        self.assertNotIn(r'F4\"><action name=\"Close', config)
        self.assertNotIn("A-F4", code)
        self.assertNotIn("<default", config.replace("<mouse><default/></mouse>", ""), "labwc's default keys (Alt+F4 among them) are not loaded")
        self.assertIn(r'<keybind key=\"F9\"><action name=\"Close\"/>', config)
        self.assertIn(r'<keybind key=\"$m-q\"><action name=\"Close\"/>', config)

    def test_the_right_click_menus_have_no_exit(self):
        text = function_text(read(WAYLAND), "write_labwc_config")
        menu = text[text.index("<openbox_menu>"):text.index("</openbox_menu>")]
        self.assertIn('menu id="root-menu"', menu)
        self.assertIn('menu id="client-menu"', menu)
        self.assertNotIn("Exit", menu)
        self.assertNotIn("Reconfigure", menu)

    def test_a_second_start_with_labwc_already_up_still_knows_the_display(self):
        body = function_text(read(WAYLAND), "start_labwc")
        early = body[: body.index("rm -f")]
        self.assertIn("already running", early)
        self.assertIn("WAYLAND_DISPLAY=$(ls", early, "wl_write_env reads it: unbound on a second start otherwise")
        self.assertIn("export WAYLAND_DISPLAY", early)

    def test_an_image_from_the_sway_days_is_refused_with_a_plain_message(self):
        start = function_text(read(WAYLAND), "wl_do_start")
        self.assertIn("command -v labwc", start)
        self.assertIn("older image", start)
        self.assertLess(start.index("command -v labwc"), start.index("gate"))

    def test_stop_ends_what_it_started_and_never_kills_by_name(self):
        code = read(WAYLAND)
        stop = function_text(code, "wl_do_stop")
        for key in ("ws-view", "ws-ctl", "wayvnc-view", "wayvnc-ctl"):
            self.assertIn("stop_wl " + key, stop)
        self.assertNotIn("pkill", code)
        self.assertNotIn("killall", code)

    def test_the_hyprctl_stand_in_maps_exec_and_kill_to_labwc_and_answers_ok_to_the_rest(self):
        shim = read(HYPRCTL)
        self.assertIn('setsid sh -c "$cmd"', shim)
        self.assertIn("pm-sbx-toplevel close", shim)
        self.assertIn("echo ok", shim)
        self.assertNotIn("swaymsg", shim)

    def test_the_boot_hook_knows_the_bus_user_on_arch(self):
        boot = read(BOOT)
        self.assertIn("id -u dbus", boot)
        self.assertIn('chown "$bus_user:$bus_user" /run/dbus', boot)
        self.assertNotIn("chown messagebus:messagebus", boot)


class TokenFixture:
    """Runs make_tokens of the Wayland file against a temp folder standing in for /run/pm-sbx and the state folder."""

    def __init__(self, test):
        self.dir = tempfile.mkdtemp(prefix="pm-sbx-tok-")
        test.addCleanup(shutil.rmtree, self.dir, True)
        self.run_dir = os.path.join(self.dir, "run")
        self.vnc_dir = os.path.join(self.dir, "vnc")
        os.makedirs(self.run_dir)
        os.makedirs(self.vnc_dir)
        start = read(START)
        wayland = read(WAYLAND)
        self.preamble = "\n".join([function_text(start, "rand8"), function_text(start, "valid_vnc_password"), function_text(wayland, "make_tokens")])

    def push(self, name, value):
        with open(os.path.join(self.run_dir, name), "w", encoding="utf-8", newline="") as handle:
            handle.write(value)

    def run(self):
        run_dir = self.run_dir.replace("\\", "/")
        vnc_dir = self.vnc_dir.replace("\\", "/")
        code = (
            "set -u\n"
            'PUSHED_VIEW="%s/vnc-view.pass"\nPUSHED_CONTROL="%s/vnc-control.pass"\nVNCDIR="%s"\n'
            'log() { echo "LOG: $*"; }\n'
            'die() { echo "DIE($2): $1"; exit "${2:-1}"; }\n'
            "%s\nmake_tokens\necho CHANGED=$WL_TOKENS_CHANGED\n"
        ) % (run_dir, run_dir, vnc_dir, self.preamble)
        result = subprocess.run([BASH, "-c", code], capture_output=True, text=True, timeout=60)
        return result.returncode, result.stdout.replace("\r", "")

    def token_file(self, name):
        with open(os.path.join(self.vnc_dir, name), encoding="utf-8", newline="") as handle:
            return handle.read()


class PanaceaTokenTests(unittest.TestCase):
    def test_the_apps_two_passwords_become_the_two_tokens_with_a_dummy_target(self):
        fx = TokenFixture(self)
        fx.push("vnc-view.pass", "ViewPass")
        fx.push("vnc-control.pass", "CtlPass1")
        code, out = fx.run()
        self.assertEqual(code, 0, out)
        self.assertEqual(fx.token_file("tok.ctl"), "CtlPass1: 127.0.0.1:1\n")
        self.assertEqual(fx.token_file("tok.view"), "ViewPass: 127.0.0.1:1\n")
        self.assertIn("CHANGED=1", out)
        self.assertNotIn("CtlPass1", out, "no secret reaches a log line")
        self.assertNotIn("ViewPass", out)
        code, out = fx.run()
        self.assertIn("CHANGED=0", out, "the same passwords keep a running websockify")

    @unittest.skipIf(os.name == "nt", "file modes are not checked on Windows")
    def test_the_token_files_are_private(self):
        fx = TokenFixture(self)
        fx.push("vnc-view.pass", "ViewPass")
        fx.push("vnc-control.pass", "CtlPass1")
        fx.run()
        for name in ("tok.ctl", "tok.view"):
            self.assertEqual(os.stat(os.path.join(fx.vnc_dir, name)).st_mode & 0o077, 0)

    def test_bad_or_equal_passwords_stop_the_start(self):
        for view, ctl in (("short", "CtlPass1"), ("SamePass", "SamePass"), ("Vie wPas", "CtlPass1")):
            fx = TokenFixture(self)
            fx.push("vnc-view.pass", view)
            fx.push("vnc-control.pass", ctl)
            code, out = fx.run()
            self.assertIn("DIE(3)", out, (view, ctl, out))

    def test_one_missing_password_stops_the_start(self):
        fx = TokenFixture(self)
        fx.push("vnc-view.pass", "ViewPass")
        code, out = fx.run()
        self.assertIn("DIE(3)", out)


if __name__ == "__main__":
    unittest.main()
