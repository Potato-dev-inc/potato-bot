"""Checks for the egress probe's internet check, and the boot hook's offline verdict.

The internet check is cut out of pm-sbx-egress-probe.sh and run in bash with a fake curl, so no network is used.
The boot hook is pinned by reading it: exit 3 from the probe must become reason=offline in boot.failed.

Run: python -I -m unittest discover -s . -p "test_*.py"
"""

import os
import re
import shutil
import subprocess
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PROBE = os.path.join(HERE, "pm-sbx-egress-probe.sh")
BOOT = os.path.join(HERE, "..", "desktop", "pm-sbx-boot.sh")
BASH = shutil.which("bash")


def read(path):
    with open(path, encoding="utf-8", newline="") as handle:
        return handle.read()


def function(text, name):
    found = re.search(r"^%s\(\) \{[^\n]*\n.*?^\}\n" % re.escape(name), text, re.S | re.M)
    if not found:
        raise AssertionError(f"{name} is not in the probe")
    return found.group(0)


FAKE_CURL = """#!/bin/bash
url="${@: -1}"
echo "$url" >>"$CALLS"
if [ -n "$FAKE_AFTER" ] && [ "$(wc -l <"$CALLS")" -gt "$FAKE_AFTER" ]; then exit 0; fi
for ok in $FAKE_OK; do
  if [ "$url" = "https://$ok/" ]; then exit 0; fi
done
echo "curl: (6) Could not resolve host" >&2
exit 6
"""


def posix(path):
    return path.replace("\\", "/")


@unittest.skipUnless(BASH, "bash is not installed")
class InternetCheck(unittest.TestCase):
    def run_check(self, ok_hosts, after="", window=0):
        folder = tempfile.mkdtemp(prefix="probe-net-")
        self.addCleanup(shutil.rmtree, folder, True)
        curl = os.path.join(folder, "fake-curl.sh")
        with open(curl, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(FAKE_CURL)
        calls = os.path.join(folder, "calls.txt")
        status_dir = os.path.join(folder, "status")
        os.makedirs(status_dir)
        text = read(PROBE)
        harness = "\n".join(
            [
                'log() { echo "pm-sbx-egress-probe: $*" >&2; }',
                'tcp_connect() { return 1; }',
                'STATUS_DIR="$PM_TEST_STATUS"',
                'PROBE_STATUS="$STATUS_DIR/egress-probe.status"',
                'CURL="$PM_TEST_CURL"',
                # the real hosts and rounds, but no real pause
                "INTERNET_HOSTS=(example.com www.cloudflare.com www.microsoft.com)",
                "INTERNET_ROUNDS=2",
                "INTERNET_SECONDS=%d" % window,
                "INTERNET_PAUSE=0",
                "INTERNET_RETRIED=0",
                function(text, "write_probe_status"),
                function(text, "fail_offline"),
                function(text, "check_internet"),
                "check_internet",
                'echo "PASSED"',
                'echo "retried=${INTERNET_RETRIED-}"',
            ]
        )
        env = dict(os.environ, PM_TEST_STATUS=posix(status_dir), PM_TEST_CURL=posix(curl), CALLS=posix(calls), FAKE_OK=" ".join(ok_hosts), FAKE_AFTER=str(after))
        result = subprocess.run([BASH, "-c", harness], capture_output=True, text=True, timeout=60, env=env)
        made = read(calls).splitlines() if os.path.exists(calls) else []
        status = read(os.path.join(status_dir, "egress-probe.status")) if os.path.exists(os.path.join(status_dir, "egress-probe.status")) else ""
        return result, made, status

    def test_the_first_host_that_answers_passes_without_trying_the_rest(self):
        result, calls, status = self.run_check(["www.cloudflare.com"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("PASSED", result.stdout)
        self.assertEqual(calls, ["https://example.com/", "https://www.cloudflare.com/"])
        self.assertEqual(status, "")

    def test_the_last_host_alone_is_enough_and_it_takes_every_try(self):
        result, calls, _ = self.run_check(["www.microsoft.com"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(calls), 3)

    def test_a_dropout_longer_than_three_rounds_still_passes_inside_the_window(self):
        result, calls, _ = self.run_check([], after=11, window=60)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(calls), 12)

    def test_a_late_answer_is_remembered_so_the_walls_get_proved_again(self):
        for hosts, after, wanted in ((["example.com"], "", "retried=0"), ([], 2, "retried=1")):
            result, _, _ = self.run_check(hosts, after=after, window=60)
            self.assertIn(wanted, result.stdout, result.stderr)

    def test_no_host_answering_is_offline_exit_3_after_the_window(self):
        result, calls, status = self.run_check([])
        self.assertEqual(result.returncode, 3, result.stderr)
        self.assertEqual(len(calls), 6, "three hosts, the two rounds that run even with no time left")
        self.assertIn("state=failed\n", status)
        self.assertIn("reason=offline\n", status)
        self.assertIn("offline", result.stderr)

    def test_the_production_settings_are_three_hosts_and_a_45_second_window(self):
        text = read(PROBE)
        self.assertIn("INTERNET_HOSTS=(example.com www.cloudflare.com www.microsoft.com)", text)
        self.assertIn("INTERNET_ROUNDS=2", text)
        self.assertIn("INTERNET_SECONDS=45", text)
        self.assertIn("INTERNET_PAUSE=3", text)


@unittest.skipUnless(BASH, "bash is not installed")
class WindowsLoopback(unittest.TestCase):
    def run_check(self, connects, gateways="10.0.0.1"):
        """`connects`: the host:port pairs whose TCP connect succeeds; every other connect times out (exit 124)."""
        text = read(PROBE)
        harness = "\n".join(
            [
                'log() { echo "pm-sbx-egress-probe: $*" >&2; }',
                'TCP_SECONDS=2',
                'STATUS_DIR=""; write_probe_status() { :; }',
                "GATEWAYS=(%s)" % gateways,
                'tcp_connect() { case " $CONNECTS " in *" $1:$2 "*) return 0;; esac; return 124; }',
                "LOOPBACK_PORTS=(9222 9229)",
                "CDP_RELAY_PORT=9330",
                function(text, "fail_probe"),
                function(text, "expect_dropped"),
                function(text, "check_windows_loopback"),
                "check_windows_loopback",
                'echo "PASSED"',
                'echo "retried=${INTERNET_RETRIED-}"',
            ]
        )
        env = dict(os.environ, CONNECTS=" ".join(connects))
        return subprocess.run([BASH, "-c", harness], capture_output=True, text=True, timeout=60, env=env)

    def test_nothing_answering_passes(self):
        result = self.run_check([])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("PASSED", result.stdout)

    def test_a_connect_to_127_0_0_1_on_a_debug_port_fails_the_probe(self):
        result = self.run_check(["127.0.0.1:9222"])
        self.assertEqual(result.returncode, 1)
        self.assertIn("Windows loopback reachable", result.stderr)

    def test_the_gateway_answering_on_the_relay_port_fails_the_probe(self):
        result = self.run_check(["10.0.0.1:9330"])
        self.assertEqual(result.returncode, 1)
        self.assertIn("walls not working", result.stderr)

    def test_a_wall_that_leaks_is_not_tried_again_and_the_internet_retry_comes_after_every_wall(self):
        result = self.run_check(["10.0.0.1:9330"])
        self.assertEqual(result.stderr.count("FAIL"), 1)
        self.assertNotIn("PASSED", result.stdout)
        main = function(read(PROBE), "main")
        for wall in ("check_walls", "check_windows_loopback", "check_metadata"):
            self.assertLess(main.index(wall), main.index("check_internet"))

    def test_walls_are_proved_again_when_the_internet_was_late(self):
        main = function(read(PROBE), "main")
        for retried, wanted in ((0, 1), (1, 2)):
            stubs = ["%s() { echo %s; }" % (n, n) for n in ("check_walls", "check_windows_loopback", "check_metadata")]
            stubs += ["%s() { :; }" % n for n in ("on_error", "check_egress_applied", "default_gateways_v4", "nameservers_v4",
                                                  "check_not_mirrored", "write_probe_status", "log")]
            stubs += ["check_internet() { INTERNET_RETRIED=%d; }" % retried, main, "main"]
            result = subprocess.run([BASH, "-c", "\n".join(stubs)], capture_output=True, text=True, timeout=60)
            self.assertEqual(result.stdout.split().count("check_walls"), wanted, result.stderr)
            self.assertEqual(result.stdout.split().count("check_metadata"), wanted)

    def test_main_runs_the_check_after_the_walls(self):
        main = function(read(PROBE), "main")
        self.assertLess(main.index("check_walls"), main.index("check_windows_loopback"))


class BootVerdict(unittest.TestCase):
    def test_the_probe_exit_3_becomes_reason_offline_and_other_failures_keep_their_text(self):
        boot = read(BOOT)
        self.assertIn('if [ "$step" = pm-sbx-egress-probe.sh ] && [ "$rc" -eq 3 ]; then fail offline; fi', boot)
        self.assertIn('fail "$step failed (exit $rc)"', boot)

    def test_the_probe_uses_exit_3_for_offline(self):
        self.assertIn("exit 3", function(read(PROBE), "fail_offline"))


if __name__ == "__main__":
    unittest.main()
