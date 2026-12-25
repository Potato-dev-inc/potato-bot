"""Contract checks for apply-recipe.py's speed work: the mirror pick, the parallel downloads, the progress numbers.

No distro, no network, no root: the pieces are pure functions or run against fakes. The real thing is timed in the sandbox
(see the speed notes in recipes/SCHEMA.md).

Run: python -I -m unittest discover -s . -p "test_*.py"
"""

import contextlib
import importlib.machinery
import importlib.util
import io
import json
import os
import shutil
import subprocess
import sys
import threading
import time
import unittest
import unittest.mock
from datetime import datetime, timedelta, timezone

HERE = os.path.dirname(os.path.abspath(__file__))
RECIPES = os.path.join(HERE, "..", "..", "recipes")


def _load():
    loader = importlib.machinery.SourceFileLoader("apply_recipe", os.path.join(HERE, "apply-recipe.py"))
    spec = importlib.util.spec_from_loader("apply_recipe", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


ar = _load()


def recipe(name):
    with open(os.path.join(RECIPES, name + ".json"), encoding="utf-8") as handle:
        return json.load(handle)


def captured(fn, *args, **kwargs):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        result = fn(*args, **kwargs)
    return result, out.getvalue()


class PrintUrisTests(unittest.TestCase):
    # Real `apt-get install --print-uris -qq` output, apt 2.8.3 on Ubuntu 24.04: without and with Acquire::ForceHash=SHA256.
    DEFAULT = (
        "'http://archive.ubuntu.com/ubuntu/pool/universe/t/tree/tree_2.1.1-2ubuntu3.24.04.2_amd64.deb' tree_2.1.1-2ubuntu3.24.04.2_amd64.deb 47360 MD5Sum:cf64672d8277fa55b79dd36e6c3947ec\n"
    )
    TEXT = (
        "'http://archive.ubuntu.com/ubuntu/pool/main/libo/libonig/libonig5_6.9.9-1build1_amd64.deb' libonig5_6.9.9-1build1_amd64.deb 172336 SHA256:605f42287d2bcb6c84f5a02377c7cd777090c5e857259a4030a571989f19dde2\n"
        "'http://archive.ubuntu.com/ubuntu/pool/main/j/jq/libjq1_1.7.1-3ubuntu0.24.04.4_amd64.deb' libjq1_1.7.1-3ubuntu0.24.04.4_amd64.deb 144432 SHA256:12ac7f0f3e8bc0a284c4be21d6f7f1e69e06f998e1988119a7c03262ae561be6\n"
        "'http://archive.ubuntu.com/ubuntu/pool/main/j/jq/jq_1.7.1-3ubuntu0.24.04.4_amd64.deb' jq_1.7.1-3ubuntu0.24.04.4_amd64.deb 65786 SHA256:afa803034086dfc969acde018c61c1962e01d699be180bb15a1c9bf01348a190\n"
        "'http://archive.ubuntu.com/ubuntu/pool/universe/t/tree/tree_2.1.1-2ubuntu3.24.04.2_amd64.deb' tree_2.1.1-2ubuntu3.24.04.2_amd64.deb 47360 SHA256:56edc302c11b1d35975ded0a38d52e98e82280b12a7a1c7a1b03e4772061731e\n"
        "WARNING: something\n"
        "'ftp://x/y.deb' y.deb 1 SHA256:" + "b" * 64 + "\n"
        "'http://x/evil' ../evil.deb 1 SHA256:" + "c" * 64 + "\n"
    )

    def test_items_are_read_and_bad_lines_dropped(self):
        items = ar.parse_print_uris(self.TEXT)
        self.assertEqual([i["name"].split("_")[0] for i in items], ["libonig5", "libjq1", "jq", "tree"])
        self.assertEqual(items[3]["size"], 47360)
        self.assertEqual(items[3]["sha256"], "56edc302c11b1d35975ded0a38d52e98e82280b12a7a1c7a1b03e4772061731e")
        self.assertEqual(ar.parse_print_uris(self.DEFAULT), [], "an MD5 line is left for apt to fetch")

    def test_the_install_count_is_the_inst_lines(self):
        text = "Reading package lists...\nInst libfoo (1.0 Ubuntu:24.04/noble [amd64])\nInst bar (2 x)\nConf libfoo (1.0)\n"
        self.assertEqual(ar.count_installs(text), 2)


class MirrorTests(unittest.TestCase):
    def test_the_list_keeps_only_http_archives_for_amd64(self):
        text = "\n".join([
            "http://free.nchc.org.tw/ubuntu/", "https://mirror.twds.com.tw/ubuntu-ports/", "ftp://old.example/ubuntu/",
            "https://mirror.twds.com.tw/ubuntu", "garbage", "http://free.nchc.org.tw/ubuntu/", ""])
        self.assertEqual(ar.parse_mirror_list(text), ["http://free.nchc.org.tw/ubuntu/", "https://mirror.twds.com.tw/ubuntu/"])

    def test_the_release_date_is_read(self):
        text = "-----BEGIN PGP SIGNED MESSAGE-----\nOrigin: Ubuntu\nSuite: noble-updates\nDate: Sat, 01 Nov 2026 12:30:00 UTC\n"
        self.assertEqual(ar.release_date(text), datetime(2026, 11, 1, 12, 30, tzinfo=timezone.utc))
        self.assertIsNone(ar.release_date("Origin: Ubuntu\n"))

    def test_a_stale_mirror_is_dropped_and_the_fastest_sample_wins(self):
        now = datetime(2026, 11, 1, 12, 0, tzinfo=timezone.utc)
        stage1 = [
            {"base": "A", "latency": 0.05, "date": now - timedelta(days=3)},   # fastest, but three days behind
            {"base": "B", "latency": 0.30, "date": now - timedelta(hours=2)},
            {"base": "C", "latency": 0.10, "date": now - timedelta(hours=1)},
            {"base": "D", "latency": 1.50, "date": now},
        ]
        best, why = ar.choose_best(stage1, {"B": 0.15, "C": 0.40})
        self.assertEqual(best["base"], "B", why)
        best, _ = ar.choose_best(stage1, {})
        self.assertEqual(best["base"], "C", "without samples the first answer decides")
        self.assertIsNone(ar.choose_best([], {})[0])
        self.assertIsNone(ar.choose_best([{"base": "X", "latency": 1, "date": None}], {})[0])

    def test_the_sources_file_is_pointed_at_the_mirror_and_nothing_else_changes(self):
        text = (
            "## header comment\nTypes: deb\nURIs: http://archive.ubuntu.com/ubuntu/\nSuites: noble noble-updates noble-backports\n"
            "Components: main universe restricted multiverse\nSigned-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg\n\n"
            "## security\nTypes: deb\nURIs: http://security.ubuntu.com/ubuntu/\nSuites: noble-security\n"
            "Components: main universe restricted multiverse\nSigned-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg\n\n"
            "Types: deb\nURIs: https://example.com/other\nSuites: stable\nComponents: main\n")
        new = ar.rewrite_sources(text, "noble", "http://free.nchc.org.tw/ubuntu/", "http://security.ubuntu.com/ubuntu/")
        self.assertIn("URIs: http://free.nchc.org.tw/ubuntu/\nSuites: noble noble-updates noble-backports", new)
        self.assertIn("URIs: http://security.ubuntu.com/ubuntu/\nSuites: noble-security", new)
        self.assertIn("URIs: https://example.com/other", new, "a stanza that is not Ubuntu's is left alone")
        self.assertIn("## header comment", new)
        self.assertIn("Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg", new)
        same_mirror = ar.rewrite_sources(text, "noble", "http://m/ubuntu/", "http://m/ubuntu/")
        self.assertEqual(same_mirror.count("URIs: http://m/ubuntu/"), 2)
        self.assertNotIn("archive.ubuntu.com", same_mirror)

    def test_the_parallel_runner_gives_up_on_a_slow_job(self):
        def fast():
            return "fast"

        def slow():
            time.sleep(3)
            return "slow"

        started = time.monotonic()
        results = ar.run_parallel([fast, slow], 0.4)
        self.assertEqual(results, ["fast"])
        self.assertLess(time.monotonic() - started, 1.5)

    def test_a_job_that_raises_is_not_a_candidate(self):
        def boom():
            raise OSError("down")

        self.assertEqual(ar.run_parallel([boom, lambda: 1], 1.0), [1])


class LookAheadTests(unittest.TestCase):
    def unit(self, key, apt=("a",), pre=(), early=False, session=None, debs=()):
        u = {"key": key, "title": key, "pre": list(pre), "apt": list(apt), "debs": list(debs), "post": []}
        if early:
            u["early_pre"] = True
        if session:
            u["session"] = session
        return u

    def test_a_unit_without_pre_lines_may_start_early(self):
        nxt = self.unit("xfce")
        self.assertIs(ar.lookahead_candidate([nxt, self.unit("coding", pre=["x"])]), nxt)

    def test_post_only_and_session_units_are_passed_over(self):
        post_only = self.unit("pnpm", apt=())
        nxt = self.unit("coding", pre=["curl ..."], early=True)
        self.assertIs(ar.lookahead_candidate([post_only, self.unit("s", apt=(), session="xfce4"), nxt]), nxt)

    def test_pre_lines_without_the_flag_stop_the_chain(self):
        self.assertIsNone(ar.lookahead_candidate([self.unit("zorin", pre=["add-apt-repository"]), self.unit("later")]))
        self.assertIsNone(ar.lookahead_candidate([]))

    def test_the_zorin_look_adds_its_ppa_before_the_one_shared_update(self):
        # A fresh distro has no apt lists when the look's pre lines run, so the first pre line refreshes them itself.
        # The PPA line must come after the tool that adds it is installed.
        pre = recipe("zorin-look")["pre"]
        self.assertTrue("apt-get update" in pre[0] and "apt-get install" in pre[0], "the first pre line refreshes apt lists")
        ppa = [i for i, line in enumerate(pre) if "add-apt-repository" in line and "ppa:zorinos/stable" in line]
        self.assertEqual(len(ppa), 1, "the PPA is added once")
        self.assertTrue(any("apt-get install" in line for line in pre[:ppa[0]]), "the tool that adds the PPA is installed first")

    def test_the_coding_recipe_says_its_pre_lines_may_run_early(self):
        coding = recipe("coding")
        self.assertIs(coding.get("early_pre"), True)
        text = " ".join(coding["pre"])
        for tool in ("install", "curl", "gpg", "echo"):
            self.assertIn(tool, text)  # only tools a stock Ubuntu has
        self.assertNotIn("apt-get", text)

    def test_the_flag_comes_through_the_unit_and_does_not_change_its_digest(self):
        unit = ar.make_unit("coding", "Coding tools", recipe("coding"))
        self.assertTrue(unit["early_pre"])
        plain = {k: v for k, v in unit.items() if k != "early_pre"}
        self.assertEqual(ar.unit_digest(unit, "h"), ar.unit_digest(plain, "h"))
        with self.assertRaises(ar.UsageError):
            ar.check_block({"early_pre": "yes"}, "x")


class RunnerTests(unittest.TestCase):
    def setUp(self):
        import tempfile
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.log = os.path.join(self.dir.name, "log", "apply.log")
        self.runner = ar.Runner(False, "/x/assets", self.log)

    def test_stream_hands_over_each_line_logs_it_and_reports_failure(self):
        seen = []
        self.runner.stream([sys.executable, "-c", "print('Unpacking a');print('Setting up a')"], "t", "test", on_line=seen.append)
        self.assertEqual(seen, ["Unpacking a", "Setting up a"])
        with open(self.log, encoding="utf-8") as handle:
            self.assertIn("Setting up a", handle.read())
        with self.assertRaises(ar.StepError):
            self.runner.stream([sys.executable, "-c", "import sys;sys.exit(100)"], "t", "test")

    def test_stream_ticks_while_a_command_is_quiet(self):
        ticks = []
        self.runner.stream([sys.executable, "-c", "import time;time.sleep(0.35)"], "t", "test", on_tick=lambda: ticks.append(1), tick=0.1)
        self.assertGreaterEqual(len(ticks), 2)

    def test_the_dpkg_audit_names_half_installed_and_unconfigured_packages(self):
        audit = (
            "The following packages are in a mess due to serious problems during" + chr(10) +
            "installation.  They must be reinstalled for them (and any packages" + chr(10) +
            "that depend on them) to function properly:" + chr(10) +
            " libxkbregistry0:amd64 library to query available RMLVO" + chr(10) + chr(10) +
            "The following packages have been unpacked but not yet configured." + chr(10) +
            "They must be configured using dpkg --configure or the configure" + chr(10) +
            "menu option in dselect for them to work:" + chr(10) +
            " evince               Document viewer" + chr(10))
        from unittest import mock
        done = subprocess.CompletedProcess([], 0, stdout=audit, stderr="")
        with mock.patch.object(subprocess, "run", return_value=done):
            result = self.runner._dpkg_audit()
        self.assertEqual(result, {"mess": ["libxkbregistry0:amd64"], "unconfigured": ["evince"]})
        with mock.patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0, stdout="", stderr="")):
            self.assertEqual(self.runner._dpkg_audit(), {"mess": [], "unconfigured": []})

    def test_a_failed_mirror_puts_the_original_sources_back(self):
        sources = os.path.join(self.dir.name, "ubuntu.sources")
        orig = os.path.join(self.dir.name, "orig")
        with open(sources, "w", encoding="utf-8") as handle:
            handle.write("URIs: http://mirror.example/ubuntu/" + chr(10))
        with open(orig, "w", encoding="utf-8") as handle:
            handle.write("URIs: http://archive.ubuntu.com/ubuntu/" + chr(10))
        old = (ar.SOURCES_FILE, ar.SOURCES_ORIG)
        ar.SOURCES_FILE, ar.SOURCES_ORIG = sources, orig
        self.addCleanup(lambda: setattr(ar, "SOURCES_FILE", old[0]) or setattr(ar, "SOURCES_ORIG", old[1]))
        self.assertFalse(self.runner.fall_back_to_archive(), "no mirror was picked: nothing to undo")
        self.runner.mirror = "http://mirror.example/ubuntu/"
        self.assertTrue(self.runner.fall_back_to_archive())
        with open(sources, encoding="utf-8") as handle:
            self.assertIn("archive.ubuntu.com", handle.read())
        self.assertIsNone(self.runner.mirror)
        self.assertFalse(self.runner.fall_back_to_archive(), "only once")


class ReporterTests(unittest.TestCase):
    def lines(self, out):
        rows = []
        for line in out.splitlines():
            parts = line.split(" ", 2)
            n, total = parts[1].split("/")
            rows.append((int(n), int(total), parts[2] if len(parts) > 2 else ""))
        return rows

    def test_the_number_never_goes_down_and_is_1000_only_at_the_end(self):
        clock = [0.0]
        rep = ar.Reporter([10.0, 30.0, 60.0], clock=lambda: clock[0])

        def run():
            rep.update(0.0, "start", True)
            for index, fractions in enumerate([(0.2, 0.9, 1.0), (0.5, 0.4, 1.0), (0.1, 1.0)]):
                rep.begin(index)
                for fraction in fractions:
                    clock[0] += 1.0
                    rep.update(fraction, "x%d %s" % (index, fraction))
            rep.finish("done")

        _, out = captured(run)
        rows = self.lines(out)
        numbers = [r[0] for r in rows]
        self.assertEqual(numbers, sorted(numbers))
        self.assertTrue(all(r[1] == 1000 for r in rows))
        self.assertEqual(rows[-1][:2], (1000, 1000))
        self.assertTrue(all(n < 1000 for n in numbers[:-1]))

    def test_lines_are_not_repeated_or_flooded(self):
        clock = [0.0]
        rep = ar.Reporter([1.0], clock=lambda: clock[0])
        _, out = captured(lambda: [rep.update(0.5, "same"), rep.update(0.5, "same"), rep.update(0.51, "other"),
                                   rep.update(0.52, "forced", True)])
        texts = [r[2] for r in self.lines(out)]
        self.assertEqual(texts, ["same", "forced"], "the same line twice and a line inside the gap are dropped")

    def test_units_weigh_what_they_install_and_a_recipe_can_say_so(self):
        small = {"apt": ["a"], "debs": [], "post": [], "pre": []}
        big = {"apt": ["a"] * 20, "debs": [{"url": "https://x/y.deb"}], "post": ["x"] * 10, "pre": []}
        self.assertLess(ar.unit_weight(small), ar.unit_weight(big))
        self.assertEqual(ar.unit_weight(dict(small, size_mb=123)), 123.0)

    def test_stages_follow_what_the_unit_has(self):
        names = lambda u: [n for n, _ in ar.unit_stages(u)]
        self.assertEqual(names({"pre": [], "apt": ["a"], "debs": [], "post": []}), ["download", "install"])
        self.assertEqual(names({"pre": ["l"], "apt": ["a"], "debs": [], "post": ["p"]}), ["pre", "download", "install", "post"])
        self.assertEqual(names({"pre": [], "apt": [], "debs": [], "post": ["p"]}), ["post"])

    def test_the_unit_text_names_the_unit(self):
        rep = ar.Reporter([1.0])
        up = ar.UnitProgress(rep, "XFCE desktop", ar.unit_stages({"pre": [], "apt": ["a"], "debs": [], "post": []}))
        _, out = captured(lambda: up.at("download", 0.5, "Downloading 1 of 2 MB", True))
        self.assertIn("XFCE desktop: Downloading 1 of 2 MB", out)
        self.assertTrue(out.startswith("PROGRESS "))
        n = int(out.split()[1].split("/")[0])
        self.assertTrue(0 < n < 1000)


class DownloadTests(unittest.TestCase):
    def test_the_line_has_sizes_speed_and_time_left(self):
        mb = 1048576
        text = ar.download_line(120 * mb, 340 * mb, 4.1 * mb)
        self.assertTrue(text.startswith("Downloading 120 of 340 MB"), text)
        self.assertIn("4.1 MB/s", text)
        self.assertIn("about 53 s left", text)
        self.assertEqual(ar.download_line(0, 0, 0), "Downloading")
        self.assertNotIn("left", ar.download_line(1 * mb, 340 * mb, 0))

    def test_the_fetcher_runs_tasks_side_by_side_and_counts_bytes(self):
        started = []
        gate = threading.Barrier(3, timeout=5)

        def make(size):
            def run(on_bytes):
                started.append(size)
                gate.wait()  # three tasks must be running at the same moment
                on_bytes(size)
            return ar.FetchTask("t%d" % size, size, run, required=False)

        fetcher = ar.Fetcher([make(10), make(30), make(20)], workers=3)
        self.assertEqual(fetcher.total, 60)
        fetcher.start()
        seen = []
        ar.wait_fetchers([fetcher], lambda done, total, speed: seen.append((done, total)), interval=0.05)
        self.assertEqual(fetcher.done, 60)
        self.assertEqual(seen[-1], (60, 60))
        self.assertEqual(sorted(started), [10, 20, 30])

    def test_biggest_first_and_a_failed_task_is_recorded_not_raised(self):
        order = []
        lock = threading.Lock()

        def make(name, size, fail=False):
            def run(on_bytes):
                with lock:
                    order.append(name)
                if fail:
                    raise ar.StepError("no route")
                on_bytes(size)
            return ar.FetchTask(name, size, run, required=False)

        tasks = [make("small", 1), make("big", 100, fail=True), make("mid", 10)]
        fetcher = ar.Fetcher(tasks, workers=1)
        fetcher.start()
        ar.wait_fetchers([fetcher], lambda *a: None, interval=0.02)
        self.assertEqual(order, ["big", "mid", "small"])
        self.assertEqual([t.error for t in tasks], [None, "no route", None])

    def test_a_retry_takes_its_bytes_back(self):
        # on_bytes(-n) after a failed attempt keeps the bar honest
        fetcher = ar.Fetcher([], workers=1)
        fetcher._on_bytes(50)
        fetcher._on_bytes(-50)
        self.assertEqual(fetcher.done, 0)


class PlanTests(unittest.TestCase):
    """The dry run prints the commands without root, a distro or a network."""

    def run_plan(self, *extra):
        script = os.path.join(HERE, "apply-recipe.py")
        proc = subprocess.run([sys.executable, "-I", script, "--recipes-dir", RECIPES, "--dry-run", "--recipe", "xfce",
                               "--recipe", "coding", "--opt", "coding.pkg=pnpm"] + list(extra),
                              capture_output=True, text=True, timeout=60)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        return proc.stdout

    def test_every_apt_install_leaves_out_recommends_and_quiets_the_update_jobs(self):
        out = self.run_plan()
        installs = [l for l in out.splitlines() if "apt-get install" in l]
        self.assertTrue(installs)
        for line in installs:
            self.assertIn("--no-install-recommends", line)
        self.assertIn("mask packagekit, unattended-upgrades", out)
        self.assertIn("choose the fastest nearby Ubuntu mirror", out)
        self.assertLess(out.index("choose the fastest"), out.index("apt-get update"))
        self.assertLess(out.index("mask packagekit"), out.index("apt-get update"))

    def test_chrome_is_its_own_recipe_applied_right_after_base(self):
        self.assertEqual(recipe("base")["debs"], [])
        chrome = recipe("chrome")
        ar.validate_recipe("chrome", chrome)
        self.assertEqual(chrome["requires"], "base")
        self.assertIn("google-chrome-stable_current_amd64.deb", chrome["debs"][0]["url"])
        for lib in ("libnss3", "libgbm1", "libasound2t64", "libatk-bridge2.0-0t64", "libgtk-3-0t64", "xdg-utils",
                    "fonts-liberation", "libvulkan1", "wget"):
            self.assertIn(lib, recipe("base")["apt"])
        self.assertFalse(any("chrome" in line for line in recipe("base")["post"]))
        script = os.path.join(HERE, "apply-recipe.py")
        proc = subprocess.run([sys.executable, "-I", script, "--recipes-dir", RECIPES, "--dry-run",
                               "--recipe", "chrome", "--recipe", "xfce"],
                              capture_output=True, text=True, timeout=60)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        out = proc.stdout
        base_install = out.index("xvfb")
        chrome_deb = out.index("google-chrome-stable_current_amd64.deb")
        xfce = out.index("xfce4-session")
        self.assertLess(base_install, chrome_deb)
        self.assertLess(chrome_deb, xfce)

    def test_novnc_is_not_an_apt_dependency_of_the_base(self):
        base = recipe("base")
        self.assertNotIn("novnc", base["apt"])
        out = self.run_plan()
        self.assertIn("pm-sbx-novnc-lite.sh", out)
        self.assertNotRegex(out, r"apt-get install[^\n]* novnc( |$)")

    def test_the_desktop_things_the_spec_needs_are_still_in_the_base(self):
        base = recipe("base")
        for needed in ("xvfb", "x11vnc", "websockify", "xdotool", "imagemagick", "xclip", "fonts-noto-cjk",
                       "fonts-noto-color-emoji", "xterm", "pcmanfm", "mousepad", "evince"):
            self.assertIn(needed, base["apt"])
        xfce = recipe("xfce")
        self.assertIn("xfce4-session", xfce["apt"])

    def test_linux_mint_is_a_cinnamon_desktop(self):
        mint = recipe("mint")
        ar.validate_recipe("mint", mint)
        self.assertEqual(mint["exclusive"], "desktop")
        self.assertEqual(mint["session"], "cinnamon")
        self.assertIn("cinnamon", mint["apt"])
        script = os.path.join(HERE, "apply-recipe.py")
        proc = subprocess.run([sys.executable, "-I", script, "--recipes-dir", RECIPES, "--dry-run", "--recipe", "mint"],
                              capture_output=True, text=True, timeout=60)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertIn("PM_SBX_SESSION=cinnamon", proc.stdout)

    def test_a_bad_size_estimate_is_refused(self):
        with self.assertRaises(ar.UsageError):
            ar.check_block({"size_mb": -1}, "x")
        with self.assertRaises(ar.UsageError):
            ar.check_block({"size_mb": "big"}, "x")
        ar.check_block({"size_mb": 12.5}, "x")

    def test_a_changed_estimate_does_not_make_a_finished_step_run_again(self):
        unit = {"key": "k", "title": "t", "pre": [], "apt": ["a"], "debs": [], "post": []}
        self.assertEqual(ar.unit_digest(unit, "h"), ar.unit_digest(dict(unit, size_mb=99), "h"))


class UnitDigestTests(unittest.TestCase):
    """Each unit's skip digest covers its own definition and only the guest files its lines name."""

    def setUp(self):
        import tempfile
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        # Layout like the installed copy: <guest>/desktop (the assets) next to <guest>/egress and <guest>/control.
        self.guest = self.dir.name
        self.assets = os.path.join(self.guest, "desktop")
        for rel, text in {"desktop/pm-no-wslg.sh": "a", "desktop/apply-recipe.py": "x",
                          "egress/pm-sbx-egress.sh": "e", "control/pm-sbx-control": "c"}.items():
            path = os.path.join(self.guest, rel)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w", encoding="utf-8") as fh:
                fh.write(text)

    def write(self, rel, text):
        with open(os.path.join(self.guest, rel), "w", encoding="utf-8") as fh:
            fh.write(text)

    def digest(self, unit):
        return ar.unit_digest(unit, ar.unit_files_digest(unit, self.assets))

    def unit(self, post):
        return {"key": "u", "title": "u", "pre": [], "apt": [], "debs": [], "post": post}

    def test_only_the_files_a_unit_names_change_its_digest(self):
        egress = self.unit(['tr -d "\\r" < "$PM_SBX_GUEST/egress/pm-sbx-egress.sh" > /x'])
        wslg = self.unit(['tr -d "\\r" < "$PM_SBX_ASSETS/pm-no-wslg.sh" > /y'])
        before = (self.digest(egress), self.digest(wslg))
        self.write("control/pm-sbx-control", "changed")
        self.write("desktop/apply-recipe.py", "changed")
        self.assertEqual((self.digest(egress), self.digest(wslg)), before)
        self.write("egress/pm-sbx-egress.sh", "changed")
        self.assertNotEqual(self.digest(egress), before[0])
        self.assertEqual(self.digest(wslg), before[1])

    def test_a_bare_folder_reference_hashes_the_whole_folder(self):
        bare = self.unit(['cp -r "$PM_SBX_GUEST/" /x/'])
        before = self.digest(bare)
        self.write("control/pm-sbx-control", "changed")
        self.assertNotEqual(self.digest(bare), before)

    def test_a_unit_with_no_file_lines_ignores_guest_files(self):
        plain = self.unit(["echo hello"])
        before = self.digest(plain)
        self.write("desktop/pm-no-wslg.sh", "changed")
        self.write("egress/pm-sbx-egress.sh", "changed")
        self.assertEqual(self.digest(plain), before)

    def test_a_changed_definition_reruns_the_unit(self):
        before = self.digest(self.unit(["echo one"]))
        self.assertNotEqual(self.digest(self.unit(["echo two"])), before)

    def test_a_missing_named_file_has_a_digest_and_is_not_an_error(self):
        gone = self.unit(['cat "$PM_SBX_ASSETS/absent.sh"'])
        self.assertTrue(self.digest(gone))
        self.write("desktop/pm-no-wslg.sh", "changed")
        self.assertTrue(self.digest(gone))


class DebRetryTests(unittest.TestCase):
    """A direct .deb download: the shared waits, a half-written file removed, bytes taken back off the bar."""

    def setUp(self):
        import tempfile
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.saved_cache = ar.DEB_CACHE
        ar.DEB_CACHE = os.path.join(self.dir.name, "debs")
        self.addCleanup(setattr, ar, "DEB_CACHE", self.saved_cache)
        self.runner = ar.Runner(False, "/x/assets", os.path.join(self.dir.name, "apply.log"))
        self.deb = {"url": "https://example.test/pkg_1.0_amd64.deb", "sha256": None}
        self.slept = []
        patcher = unittest.mock.patch.object(ar.time, "sleep", side_effect=self.slept.append)
        patcher.start()
        self.addCleanup(patcher.stop)

    def scripted(self, outcomes):
        """A _fetch_once stand-in: each call either raises the next OSError in `outcomes` or writes the file (sha of 'ok')."""
        calls = []

        def fake(runner, url, name, part, count):
            calls.append(part)
            count(7)
            outcome = outcomes.pop(0) if outcomes else None
            if isinstance(outcome, Exception):
                with open(part, "wb") as fh:
                    fh.write(b"half")
                raise outcome
            with open(part, "wb") as fh:
                fh.write(b"ok")
            return "f" * 64, 2

        return fake, calls

    def test_two_failures_then_success_waits_five_then_fifteen_seconds(self):
        fake, calls = self.scripted([OSError("reset"), OSError("timeout")])
        seen = []
        with unittest.mock.patch.object(ar.Runner, "_fetch_once", fake):
            path = self.runner.fetch_deb(self.deb, on_bytes=seen.append)
        self.assertEqual(len(calls), 3)
        self.assertEqual(self.slept, [5, 15])
        self.assertTrue(os.path.isfile(path))
        self.assertFalse(os.path.exists(path + ".part"))
        self.assertEqual(sum(seen), 7 * 3 - 7 * 2)  # each failed try took its 7 bytes back

    def test_five_failures_give_up_with_a_clear_error_and_no_partial_file(self):
        fake, calls = self.scripted([OSError(x) for x in "abcde"])
        with unittest.mock.patch.object(ar.Runner, "_fetch_once", fake):
            with self.assertRaises(ar.StepError) as caught:
                self.runner.fetch_deb(self.deb)
        self.assertEqual(len(calls), 5)
        self.assertIn("NETWORK: download of", str(caught.exception))
        self.assertEqual(self.slept, [5, 15, 30, 60])
        self.assertFalse(os.path.exists(os.path.join(ar.DEB_CACHE, "pkg_1.0_amd64.deb.part")))

    def test_a_checksum_mismatch_is_tried_again_too(self):
        pinned = dict(self.deb, sha256="0" * 64)
        calls = []

        def fake(runner, url, name, part, count):
            calls.append(1)
            with open(part, "wb") as fh:
                fh.write(b"bad")
            return "1" * 64, 3

        with unittest.mock.patch.object(ar.Runner, "_fetch_once", fake):
            with self.assertRaises(ar.StepError) as caught:
                self.runner.fetch_deb(pinned)
        self.assertEqual(len(calls), 5)
        self.assertIn("checksum mismatch", str(caught.exception))

    def test_a_download_cut_in_the_middle_is_tried_again(self):
        fake, calls = self.scripted([ar.http.client.IncompleteRead(b"half")])
        with unittest.mock.patch.object(ar.Runner, "_fetch_once", fake):
            self.runner.fetch_deb(self.deb)
        self.assertEqual(len(calls), 2)

    def test_a_redirect_is_not_retried(self):
        def fake(runner, url, name, part, count):
            raise ar.StepError("redirected")

        with unittest.mock.patch.object(ar.Runner, "_fetch_once", fake):
            with self.assertRaises(ar.StepError):
                self.runner.fetch_deb(self.deb)
        self.assertEqual(self.slept, [])


GOOD_SOURCES = ("Types: deb\nURIs: http://archive.ubuntu.com/ubuntu/\nSuites: noble noble-updates\n"
                "Components: main universe\nSigned-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg\n\n"
                "Types: deb\nURIs: http://security.ubuntu.com/ubuntu/\nSuites: noble-security\n"
                "Components: main universe\nSigned-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg\n")


class SourcesOrigTrustTests(unittest.TestCase):
    """A copy of the apt sources from the pm-owned folder is only trusted when it is plain Ubuntu archive sources."""

    def test_plain_ubuntu_sources_are_trusted(self):
        self.assertTrue(ar.sources_orig_is_safe(GOOD_SOURCES.encode()))
        for missing in ("noble-security", "noble noble-updates"):
            self.assertFalse(ar.sources_orig_is_safe(GOOD_SOURCES.replace(missing, "noble").encode()), missing)

    def test_anything_else_is_not(self):
        for text in (
            "URIs: http://evil.example/ubuntu/\n",
            "URIs: http://archive.ubuntu.com.evil.example/ubuntu/\n",
            "URIs: http://archive.ubuntu.com@evil.example/ubuntu/\n",
            GOOD_SOURCES + "Trusted: yes\n",
            GOOD_SOURCES + "Signed-By: /home/pm/key.gpg\n",
            "Types: deb\nSuites: noble\n",
            "Types: rpm\nURIs: http://archive.ubuntu.com/ubuntu/\n",
            "URIs: http://archive.ubuntu.com/ubuntu/\n Suites: noble\n",
        ):
            self.assertFalse(ar.sources_orig_is_safe(text.encode()), text)
        self.assertFalse(ar.sources_orig_is_safe(b"\xff\xfe"))


POSIX = os.name == "posix" and hasattr(os, "symlink")


@unittest.skipUnless(POSIX, "needs symbolic links and unix permissions")
class RootFolderSafetyTests(unittest.TestCase):
    """Root reads and writes its state only in its own folder, never follows a planted link, and never chowns."""

    def setUp(self):
        import tempfile
        self.dir = tempfile.mkdtemp(prefix="pm-recipe-safe-")
        self.victim = os.path.join(self.dir, "victim")
        with open(self.victim, "w", encoding="utf-8") as handle:
            handle.write("keep")
        os.chmod(self.victim, 0o640)
        self.before = os.stat(self.victim)
        self.root_dir = os.path.join(self.dir, "root-only")
        self.state = os.path.join(self.root_dir, "recipes-state.json")
        for name in ("chown", "fchown", "lchown"):
            if hasattr(os, name):
                patcher = unittest.mock.patch.object(os, name, side_effect=AssertionError("nothing may be chowned"))
                patcher.start()
                self.addCleanup(patcher.stop)

    def assert_victim_untouched(self):
        after = os.stat(self.victim)
        self.assertEqual((after.st_uid, after.st_gid, after.st_mode), (self.before.st_uid, self.before.st_gid, self.before.st_mode))
        with open(self.victim, encoding="utf-8") as handle:
            self.assertEqual(handle.read(), "keep")

    def test_a_planted_state_link_is_not_read(self):
        os.makedirs(self.root_dir, mode=0o700)
        with open(self.victim, "w", encoding="utf-8") as handle:
            handle.write('{"base": "digest"}')
        os.symlink(self.victim, self.state)
        self.assertEqual(ar.load_state(self.state), {})

    def test_saving_the_state_does_not_follow_planted_links(self):
        os.makedirs(self.root_dir, mode=0o700)
        os.symlink(self.victim, self.state)
        os.symlink(self.victim, self.state + ".tmp")
        ar.save_state(self.state, {"base": "digest"})
        self.assert_victim_untouched()
        self.assertFalse(os.path.islink(self.state))
        self.assertEqual(ar.load_state(self.state), {"base": "digest"})

    def test_a_state_folder_that_is_a_link_or_open_to_others_is_refused(self):
        real = os.path.join(self.dir, "real")
        os.makedirs(real, mode=0o700)
        os.symlink(real, self.root_dir)
        with self.assertRaises(OSError):
            ar.save_state(self.state, {"a": "b"})
        self.assertEqual(os.listdir(real), [])
        self.assertEqual(ar.load_state(self.state), {})
        os.unlink(self.root_dir)
        os.makedirs(self.root_dir)
        os.chmod(self.root_dir, 0o777)
        with self.assertRaises(OSError):
            ar.save_state(self.state, {"a": "b"})

    def test_an_old_plain_state_file_is_moved_once_and_an_old_link_is_ignored(self):
        old = os.path.join(self.dir, "old-state.json")
        with open(old, "w", encoding="utf-8") as handle:
            handle.write('{"base": "digest", "bad": 5}')
        self.assertEqual(ar.load_state(self.state, old), {"base": "digest"})
        self.assertTrue(os.path.isfile(self.state))
        os.unlink(old)
        self.assertEqual(ar.load_state(self.state), {"base": "digest"})
        other = os.path.join(self.dir, "other", "recipes-state.json")
        os.symlink(self.victim, old)
        self.assertEqual(ar.load_state(other, old), {})
        self.assertFalse(os.path.exists(other))

    def use_sources(self, orig_path):
        sources = os.path.join(self.dir, "ubuntu.sources")
        with open(sources, "w", encoding="utf-8") as handle:
            handle.write("URIs: http://mirror.example/ubuntu/\n")
        old = (ar.SOURCES_FILE, ar.SOURCES_ORIG)
        ar.SOURCES_FILE, ar.SOURCES_ORIG = sources, orig_path
        self.addCleanup(lambda: setattr(ar, "SOURCES_FILE", old[0]) or setattr(ar, "SOURCES_ORIG", old[1]))
        return sources

    def test_the_restore_never_uses_a_planted_link(self):
        os.makedirs(self.root_dir, mode=0o700)
        orig = os.path.join(self.root_dir, "ubuntu.sources.orig")
        with open(self.victim, "w", encoding="utf-8") as handle:
            handle.write("URIs: http://archive.ubuntu.com/ubuntu/\n")
        os.symlink(self.victim, orig)
        sources = self.use_sources(orig)
        runner = ar.Runner(False, "/x/assets", os.path.join(self.dir, "log.txt"))
        runner.mirror = "http://mirror.example/ubuntu/"
        self.assertFalse(runner.fall_back_to_archive())
        with open(sources, encoding="utf-8") as handle:
            self.assertIn("mirror.example", handle.read())

    def test_old_sources_are_moved_only_when_they_are_plain_ubuntu_sources(self):
        old = os.path.join(self.dir, "old.orig")
        new = os.path.join(self.root_dir, "ubuntu.sources.orig")
        with open(old, "w", encoding="utf-8") as handle:
            handle.write("URIs: http://evil.example/ubuntu/\n")
        self.assertIsNone(ar.read_root_file(new, old, ar.sources_orig_is_safe))
        self.assertFalse(os.path.exists(new))
        with open(old, "w", encoding="utf-8") as handle:
            handle.write(GOOD_SOURCES)
        self.assertEqual(ar.read_root_file(new, old, ar.sources_orig_is_safe).decode(), GOOD_SOURCES)
        self.assertTrue(os.path.isfile(new))

    def test_saving_the_original_sources_does_not_follow_a_planted_link(self):
        os.makedirs(self.root_dir, mode=0o700)
        orig = os.path.join(self.root_dir, "ubuntu.sources.orig")
        os.symlink(self.victim, orig + ".tmp")
        ar.write_root_file(orig, GOOD_SOURCES.encode())
        self.assert_victim_untouched()

    def test_truncating_logs_leaves_links_alone(self):
        folder = os.path.join(self.dir, "log")
        os.makedirs(folder)
        plain = os.path.join(folder, "plain.log")
        with open(plain, "w", encoding="utf-8") as handle:
            handle.write("text")
        link = os.path.join(folder, "link.log")
        os.symlink(self.victim, link)
        ar.truncate_plain(plain)
        ar.truncate_plain(link)
        self.assertEqual(os.path.getsize(plain), 0)
        self.assert_victim_untouched()


class ImageBuildTests(unittest.TestCase):
    """--image-build: the exported distro carries no apt lists, caches or machine identity, the state file stays."""

    def setUp(self):
        import tempfile
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.root = self.dir.name
        for rel, text in {
            "etc/apt/sources.list.d/ubuntu.sources": "URIs: http://mirror.example/ubuntu/\n",
            "var/lib/pm-sbx-root/ubuntu.sources.orig": "URIs: http://archive.ubuntu.com/ubuntu/\n",
            "var/lib/apt/lists/archive_InRelease": "list",
            "var/cache/apt/archives/x.deb": "deb",
            "var/cache/pm-sbx/debs/google-chrome.deb": "deb",
            "etc/machine-id": "0123456789abcdef",
            "var/lib/dbus/machine-id": "0123",
            "etc/ssh/ssh_host_rsa_key": "secret",
            "root/.bash_history": "ls",
            "tmp/junk/file": "x",
            "var/log/syslog": "a line of log",
            "var/log/pm-sbx/apply-recipe.log": "a log",
            "var/lib/pm-sbx-root/recipes-state.json": "{\"base\": \"d\"}",
        }.items():
            path = os.path.join(self.root, rel)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w", encoding="utf-8") as fh:
                fh.write(text)

    def read(self, rel):
        with open(os.path.join(self.root, rel), encoding="utf-8") as fh:
            return fh.read()

    def test_the_image_is_cleaned_and_recorded_and_the_state_is_kept(self):
        calls = []
        runner = ar.Runner(False, "/x/assets", os.path.join(self.root, "log.txt"))
        runner.mirror = "http://mirror.example/ubuntu/"
        runner.image_clean("light", ["base", "light"], "abc", root=self.root,
                           run_apt_clean=lambda: calls.append("apt-get clean"))
        self.assertEqual(calls, ["apt-get clean"])
        self.assertEqual(self.read("etc/apt/sources.list.d/ubuntu.sources"), "URIs: http://archive.ubuntu.com/ubuntu/\n")
        self.assertFalse(os.path.exists(os.path.join(self.root, "var/lib/apt/lists/archive_InRelease")))
        self.assertFalse(os.path.exists(os.path.join(self.root, "var/cache/apt/archives/x.deb")))
        self.assertFalse(os.path.exists(os.path.join(self.root, "var/cache/pm-sbx/debs/google-chrome.deb")))
        self.assertEqual(self.read("etc/machine-id"), "")
        self.assertFalse(os.path.exists(os.path.join(self.root, "var/lib/dbus/machine-id")))
        self.assertFalse(os.path.exists(os.path.join(self.root, "etc/ssh/ssh_host_rsa_key")))
        self.assertFalse(os.path.exists(os.path.join(self.root, "root/.bash_history")))
        self.assertFalse(os.path.exists(os.path.join(self.root, "tmp/junk")))
        self.assertEqual(self.read("var/log/syslog"), "")
        self.assertEqual(self.read("var/log/pm-sbx/apply-recipe.log"), "")
        self.assertEqual(json.loads(self.read("etc/pm-sbx/image.json")),
                         {"desktop": "light", "recipes": ["base", "light"], "guest_digest": "abc"})
        self.assertEqual(self.read("var/lib/pm-sbx-root/recipes-state.json"), "{\"base\": \"d\"}")

    def test_the_desktop_is_the_exclusive_desktop_recipe(self):
        self.assertEqual(ar.desktop_of(RECIPES, ["base", "light"]), "light")
        self.assertEqual(ar.desktop_of(RECIPES, ["base", "chrome"]), None)

    def test_the_dry_run_names_every_clean_step_and_changes_nothing(self):
        script = os.path.join(HERE, "apply-recipe.py")
        proc = subprocess.run([sys.executable, "-I", script, "--recipes-dir", RECIPES, "--dry-run", "--image-build",
                               "--recipe", "light"], capture_output=True, text=True, timeout=60)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        for word in ("archive.ubuntu.com", "apt-get clean", "/var/lib/apt/lists/*", "/etc/machine-id", "/etc/pm-sbx/image.json"):
            self.assertIn(word, proc.stdout)


class DpkgConfTests(unittest.TestCase):
    """The dpkg settings for the installs: fast, quiet, and the things a package still needs are kept."""

    def test_the_config_has_the_speed_flags_and_keeps_copyright_and_english(self):
        conf = ar.DPKG_CONF.splitlines()
        self.assertIn("force-unsafe-io", conf)
        for pattern in ("/usr/share/doc/*", "/usr/share/man/*", "/usr/share/info/*", "/usr/share/locale/*"):
            self.assertIn("path-exclude=" + pattern, conf)
        self.assertIn("path-include=/usr/share/doc/*/copyright", conf)
        self.assertIn("path-include=/usr/share/locale/en*", conf)
        self.assertIn("man-db man-db/auto-update boolean false", ar.MAN_DB_SELECTION)

    def test_the_runner_writes_the_file_and_tolerates_a_missing_debconf(self):
        import tempfile
        with tempfile.TemporaryDirectory() as tmp:
            target = os.path.join(tmp, "dpkg.cfg.d", "90pm-sbx")
            log = os.path.join(tmp, "log", "apply.log")
            saved = ar.DPKG_CONF_FILE
            ar.DPKG_CONF_FILE = target
            self.addCleanup(setattr, ar, "DPKG_CONF_FILE", saved)
            runner = ar.Runner(False, "/x/assets", log)
            real_run = subprocess.run

            def no_debconf(argv, *a, **k):
                if argv and argv[0] == "debconf-set-selections":
                    raise FileNotFoundError("debconf-set-selections")
                return real_run(argv, *a, **k)

            with unittest.mock.patch.object(ar.subprocess, "run", side_effect=no_debconf):
                runner.write_dpkg_conf()
            with open(target, encoding="utf-8") as fh:
                self.assertIn("force-unsafe-io", fh.read())
            with open(log, encoding="utf-8") as fh:
                self.assertIn("debconf", fh.read())

    def test_the_dry_run_says_what_it_would_write(self):
        script = os.path.join(HERE, "apply-recipe.py")
        proc = subprocess.run([sys.executable, "-I", script, "--recipes-dir", RECIPES, "--dry-run", "--recipe", "xfce"],
                              capture_output=True, text=True, timeout=60)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertIn("/etc/dpkg/dpkg.cfg.d/90pm-sbx", proc.stdout)
        self.assertLess(proc.stdout.index("dpkg.cfg.d"), proc.stdout.index("apt-get install"))


class FakeRunner:
    """Records what a unit would run; no shell, no apt."""

    def __init__(self):
        self.calls = []
        self.dry_run = False
        self.early = {}
        self.looking = {}
        self.look_lock = threading.Lock()
        self.downloaded = 0

    def shell(self, line, what):
        self.calls.append(("shell", line))

    def apt_update(self, tell=None):
        self.calls.append(("update",))

    def __getattr__(self, name):
        raise AssertionError("unexpected runner use: " + name)


class OneAptUpdateTests(unittest.TestCase):
    """All pending units' pre lines run first; one list refresh follows; a finished unit's pre lines never run."""

    def test_a_unit_that_only_has_pre_lines_does_not_refresh_apt_itself(self):
        runner = FakeRunner()
        unit = {"key": "c", "title": "c", "pre": ["echo a"], "apt": [], "debs": [], "post": []}
        ar.run_unit(runner, unit)
        self.assertEqual(runner.calls, [])

    def test_pre_lines_of_all_pending_units_run_before_one_dry_run_update(self):
        units = [
            {"key": "a", "title": "A", "pre": ["echo a1", "echo a2"], "apt": ["x"], "debs": [], "post": []},
            {"key": "b", "title": "B", "pre": ["echo b1"], "apt": ["y"], "debs": [], "post": []},
        ]
        runner = FakeRunner()
        ar.Runner.run_pre_lines(runner, units)
        self.assertEqual(runner.calls,[("shell", "echo a1"), ("shell", "echo a2"), ("shell", "echo b1")])

    def test_the_dry_run_has_one_update_and_the_pre_lines_come_before_it(self):
        script = os.path.join(HERE, "apply-recipe.py")
        proc = subprocess.run([sys.executable, "-I", script, "--recipes-dir", RECIPES, "--dry-run", "--recipe", "xfce",
                               "--recipe", "coding", "--opt", "coding.pkg=pnpm"],
                              capture_output=True, text=True, timeout=60)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertEqual(proc.stdout.count("apt-get update"), 1)
        self.assertLess(proc.stdout.index("nodesource"), proc.stdout.index("apt-get update"))


class NetworkFallbackTests(unittest.TestCase):
    """Anything that fails on a mirror goes back to archive.ubuntu.com; a network dropout is waited out, a few times."""
    MIRROR = "http://ftp.mirror.tw/ubuntu/"
    NOVNC_FAIL = [
        "Get:1 http://ftp.mirror.tw/ubuntu noble/main amd64 novnc all 1.3.0-2 [1234 kB]",
        "Err:1 http://ftp.mirror.tw/ubuntu noble/main amd64 novnc all 1.3.0-2",
        "  Could not connect to ftp.mirror.tw:80 (203.0.113.9), connection timed out",
        "E: Failed to fetch http://ftp.mirror.tw/ubuntu/pool/main/n/novnc/novnc_1.3.0-2_all.deb  Could not connect to ftp.mirror.tw:80",
    ]

    def setUp(self):
        import tempfile
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.log = os.path.join(self.dir.name, "log", "apply.log")
        self.sources = os.path.join(self.dir.name, "ubuntu.sources")
        orig = os.path.join(self.dir.name, "orig")
        with open(self.sources, "w", encoding="utf-8") as handle:
            handle.write("URIs: " + self.MIRROR + chr(10))
        with open(orig, "w", encoding="utf-8") as handle:
            handle.write("URIs: http://archive.ubuntu.com/ubuntu/" + chr(10))
        old = (ar.SOURCES_FILE, ar.SOURCES_ORIG)
        ar.SOURCES_FILE, ar.SOURCES_ORIG = self.sources, orig
        self.addCleanup(lambda: setattr(ar, "SOURCES_FILE", old[0]) or setattr(ar, "SOURCES_ORIG", old[1]))
        self.runner = ar.Runner(False, "/x/assets", self.log)
        self.runner.mirror = self.MIRROR
        self.slept = []
        patcher = unittest.mock.patch.object(ar.time, "sleep", side_effect=self.slept.append)
        patcher.start()
        self.addCleanup(patcher.stop)

    def fake_popen(self, script, calls):
        """Popen stand-in: script(argv) -> (output lines, exit code) for each apt call, in order."""
        def popen(argv, **kwargs):
            calls.append(list(argv))
            lines, code = script(argv)

            class Proc:
                stdout = iter([line + chr(10) for line in lines])

                def wait(self):
                    return code
            return Proc()
        return popen

    def sources_text(self):
        with open(self.sources, encoding="utf-8") as handle:
            return handle.read()

    def test_network_failure_on_install_switches_to_archive_and_retries_once(self):
        calls = []
        answers = [(self.NOVNC_FAIL, 100), ([], 0), (["Setting up novnc (1.3.0-2) ..."], 0)]

        def script(argv):
            return answers.pop(0)
        with unittest.mock.patch.object(ar.subprocess, "Popen", side_effect=self.fake_popen(script, calls)):
            self.runner.apt_install(["novnc"], "test unit")
        self.assertEqual([c[:2] for c in calls], [["apt-get", "install"], ["apt-get", "update"], ["apt-get", "install"]])
        self.assertIn("archive.ubuntu.com", self.sources_text())
        self.assertNotIn("ftp.mirror.tw", self.sources_text())
        self.assertIsNone(self.runner.mirror)
        with open(self.log, encoding="utf-8") as handle:
            self.assertIn("switching sources to the Ubuntu archive", handle.read())

    HELD = ["E: Unable to correct problems, you have held broken packages."]

    def apt(self, answers, calls):
        return unittest.mock.patch.object(ar.subprocess, "Popen",
                                          side_effect=self.fake_popen(lambda argv: answers.pop(0), calls))

    def test_held_broken_packages_on_a_mirror_go_back_to_the_archive_and_retry(self):
        calls = []
        with self.apt([(self.HELD, 100), ([], 0), ([], 0)], calls):
            self.runner.apt_install(["novnc"], "test unit")
        self.assertEqual([c[1] for c in calls], ["install", "update", "install"])
        self.assertIn("archive.ubuntu.com", self.sources_text())

    def test_a_package_that_stays_broken_on_the_archive_is_raised_without_waiting(self):
        calls = []
        with self.apt([(self.HELD, 100), ([], 0), (self.HELD, 100)], calls):
            with self.assertRaises(ar.StepError) as caught:
                self.runner.apt_install(["novnc"], "test unit")
        self.assertEqual((len(calls), self.slept), (3, []))
        self.assertNotIn("NETWORK", str(caught.exception))

    def test_an_update_that_misses_a_list_is_not_accepted(self):
        # The real apt-get update answers 0 for a list it could not fetch, unless told otherwise.
        calls = []
        missing = ["W: Failed to fetch http://ftp.mirror.tw/ubuntu/dists/noble-updates/InRelease  Connection failed"]

        def script(argv):
            if "ftp.mirror.tw" not in self.sources_text():
                return ([], 0)
            return (missing, 100 if "APT::Update::Error-Mode=any" in argv else 0)
        with unittest.mock.patch.object(ar.subprocess, "Popen", side_effect=self.fake_popen(script, calls)):
            self.runner.apt_update()
        self.assertEqual(len(calls), 2)
        self.assertIn("archive.ubuntu.com", self.sources_text())
        self.assertIn('APT::Update::Error-Mode "any";', ar.APT_CONF, "the pre lines' own updates too")

    def test_a_dropout_is_waited_out_and_a_long_one_is_named_as_the_network(self):
        self.runner.mirror = None
        down = ["Err:1 http://archive.ubuntu.com noble InRelease", "  Temporary failure resolving 'archive.ubuntu.com'"]
        calls = []
        with self.apt([(down, 100), (down, 100), ([], 0)], calls):
            self.runner.apt_update()
        self.assertEqual(self.slept, [5, 15])
        self.slept.clear()
        with self.apt([(down, 100)] * 5, []):
            with self.assertRaises(ar.StepError) as caught:
                self.runner.apt_install(["novnc"], "test unit")
        self.assertEqual(self.slept, [5, 15, 30, 60])
        self.assertTrue(str(caught.exception).startswith("NETWORK: test unit failed"), caught.exception)

    def test_a_shell_line_waits_out_a_dropout_but_not_a_real_error(self):
        self.runner.mirror = None
        outputs = [("curl: (6) Could not resolve host: deb.nodesource.com", 6), ("npm error code EAI_AGAIN", 1), ("", 0),
                   ("gpg: no valid OpenPGP data found", 2)]

        def call(argv, stdout=None, **kwargs):
            line, code = outputs.pop(0)
            stdout.write(line + chr(10))
            return code
        with unittest.mock.patch.object(ar.subprocess, "call", side_effect=call):
            self.runner.shell("curl x | gpg", "Coding")
            self.assertEqual(self.slept, [5, 15])
            with self.assertRaises(ar.StepError):
                self.runner.shell("gpg", "Coding")
        self.assertEqual(self.slept, [5, 15])

    def test_a_shell_download_that_fails_on_the_mirror_goes_to_the_archive(self):
        outputs = [("E: Failed to fetch http://ftp.mirror.tw/ubuntu/pool/universe/n/novnc/novnc.deb", 100), ("", 0)]

        def call(argv, stdout=None, **kwargs):
            line, code = outputs.pop(0)
            stdout.write(line + chr(10))
            return code
        with unittest.mock.patch.object(ar.subprocess, "call", side_effect=call), self.apt([([], 0)], []):
            self.runner.shell("bash pm-sbx-novnc-lite.sh", "Desktop base")
        self.assertIn("archive.ubuntu.com", self.sources_text())
        self.assertEqual(self.slept, [])

    def test_packages_left_without_their_dependencies_are_fixed_before_installing(self):
        calls = []
        left = {"mess": [], "unconfigured": ["jq"]}
        with unittest.mock.patch.object(ar.Runner, "_dpkg_audit", return_value=left), self.apt([([], 0), ([], 0)], calls):
            self.runner.fix_broken()
        self.assertEqual([c[1] for c in calls], ["update", "install"])
        self.assertIn("--fix-broken", calls[1])

    def test_a_cut_off_runs_mirror_is_undone_when_no_mirror_answers(self):
        with unittest.mock.patch.object(ar, "run_parallel", return_value=[]):
            ar.choose_mirror(lambda text: None)
        self.assertNotIn("ftp.mirror.tw", self.sources_text())

    def test_a_mirror_with_an_old_security_list_is_not_used_for_security(self):
        def read(url, limit, timeout):
            day = "01" if url.startswith(self.MIRROR) else "05"
            return ("Suite: noble-security\nDate: Sun, %s Nov 2026 12:00:00 UTC\n" % day).encode(), 0.1
        with unittest.mock.patch.object(ar, "http_read", read):
            self.assertFalse(ar.carries_security(self.MIRROR, "noble"))
            self.assertTrue(ar.carries_security(ar.ARCHIVE_URL, "noble"))

    def test_a_failed_update_on_the_mirror_switches_once_and_retries(self):
        calls = []
        answers = [(self.NOVNC_FAIL, 100), ([], 0)]

        def script(argv):
            return answers.pop(0)
        with unittest.mock.patch.object(ar.subprocess, "Popen", side_effect=self.fake_popen(script, calls)):
            self.runner.apt_update()
        self.assertEqual(len(calls), 2)
        self.assertIn("archive.ubuntu.com", self.sources_text())

    def test_the_archive_itself_is_never_switched(self):
        self.runner.mirror = ar.ARCHIVE_URL
        calls = []

        def script(argv):
            return (self.NOVNC_FAIL, 100)
        with unittest.mock.patch.object(ar.subprocess, "Popen", side_effect=self.fake_popen(script, calls)):
            with self.assertRaises(ar.StepError):
                self.runner.apt_install(["novnc"], "test unit")
        self.assertEqual(len(calls), 5, "five tries, no mirror switch and no list refresh")
        self.assertEqual({c[1] for c in calls}, {"install"})
        self.assertIn("ftp.mirror.tw", self.sources_text())


class Answer:
    """A server's answer for the resume tests: `body` arrives, then the connection ends."""

    def __init__(self, status, body, headers):
        import io
        self.status, self.headers, self.body = status, headers, io.BytesIO(body)

    def read(self, n=-1):
        return self.body.read(n)

    def geturl(self):
        return "https://example.test/pkg_1.0_amd64.deb"

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False


class UncheckedDownloadTests(unittest.TestCase):
    """Nothing is prefetched, resumed or reused unless its sha256 can be checked."""

    def setUp(self):
        import tempfile
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.addCleanup(setattr, ar, "APT_ARCHIVES", ar.APT_ARCHIVES)
        ar.APT_ARCHIVES = self.dir.name
        self.runner = ar.Runner(False, "/x/assets", os.path.join(self.dir.name, "apply.log"))
        self.item = {"name": "a_1_all.deb", "url": "http://m/a_1_all.deb", "size": 10,
                     "sha256": ar.hashlib.sha256(b"0123456789").hexdigest()}

    def run_task(self, answers, asked):
        class Conn:
            def request(self, method, path, headers):
                asked.append(headers)

            def getresponse(self):
                return answers.pop(0)
        with unittest.mock.patch.object(ar.Connections, "get", return_value=(("http", "m"), Conn(), "/a")):
            ar.archive_task(self.item).run(lambda n: None)
        with open(os.path.join(self.dir.name, self.item["name"]), "rb") as fh:
            return fh.read()

    def test_a_captive_portal_page_spliced_onto_the_real_rest_is_thrown_away(self):
        asked = []
        answers = [Answer(200, b"<htm", {}), Answer(206, b"456789", {}), Answer(200, b"0123456789", {})]
        self.assertEqual(self.run_task(answers, asked), b"0123456789")
        self.assertEqual(asked[1]["Range"], "bytes=4-")
        self.assertNotIn("Range", asked[2])

    def test_a_cached_file_of_the_right_size_and_wrong_content_is_fetched_again(self):
        with open(os.path.join(self.dir.name, self.item["name"]), "wb") as fh:
            fh.write(b"<html>oops")
        self.assertEqual(self.run_task([Answer(200, b"0123456789", {})], []), b"0123456789")

    def test_the_plan_asks_apt_for_sha256(self):
        calls = []

        def run(argv, **kwargs):
            calls.append(argv)
            return subprocess.CompletedProcess(argv, 0, stdout="", stderr="")
        with unittest.mock.patch.object(subprocess, "run", run):
            self.runner.plan_install(["tree"])
        self.assertIn("Acquire::ForceHash=SHA256", calls[1])

    def test_unchecked_debs_of_an_older_run_are_cleared_once(self):
        root = os.path.join(self.dir.name, "root")
        marker = os.path.join(root, "debs-checked")
        old = os.path.join(self.dir.name, "old_1_all.deb")
        for expected in (False, True):
            with open(old, "wb") as fh:
                fh.write(b"x")
            self.runner.clear_unchecked_debs(marker)
            self.assertEqual(os.path.exists(old), expected, "only the first time")

    def test_security_goes_back_to_ubuntu_when_set_up_ends(self):
        sources = os.path.join(self.dir.name, "ubuntu.sources")
        with open(sources, "w", encoding="utf-8") as fh:
            fh.write("URIs: http://m/ubuntu/\nSuites: noble noble-updates\n\nURIs: http://m/ubuntu/\nSuites: noble-security\n")
        with unittest.mock.patch.object(ar, "SOURCES_FILE", sources), unittest.mock.patch.object(ar, "os_codename", lambda: "noble"):
            ar.official_security()
        with open(sources, encoding="utf-8") as fh:
            self.assertEqual(fh.read(), "URIs: http://m/ubuntu/\nSuites: noble noble-updates\n\nURIs: %s\nSuites: noble-security\n" % ar.SECURITY_URL)

    def test_a_security_list_of_unknown_age_is_not_trusted(self):
        def read(url, limit, timeout):
            if url.startswith(ar.SECURITY_URL):
                raise OSError("down")
            return b"Suite: noble-security\nDate: Sun, 01 Nov 2026 12:00:00 UTC\n", 0.1
        with unittest.mock.patch.object(ar, "http_read", read):
            self.assertFalse(ar.carries_security("http://m/ubuntu/", "noble"))


class NodeSourceNpmTests(unittest.TestCase):
    """NodeSource's nodejs conflicts with Ubuntu's npm: asking for both ended every set up with Coding tools."""

    def asked(self, recipes, sources_dir):
        """Every package the plan asks apt for."""
        out = io.StringIO()
        argv = ["--dry-run", "--recipes-dir", RECIPES]
        for recipe in recipes:
            argv += ["--recipe", recipe]
        with unittest.mock.patch.object(ar, "APT_SOURCES_DIR", sources_dir, create=True), contextlib.redirect_stdout(out):
            self.assertEqual(ar.main(argv), 0)
        words = []
        for line in out.getvalue().splitlines():
            if line.strip().startswith("+ apt-get install -y"):
                words += line.split("apt-get install -y")[1].split()
        return words

    def test_npm_is_not_asked_for_beside_nodesource(self):
        import tempfile
        with tempfile.TemporaryDirectory() as sources:
            with_coding = self.asked(["coding", "xfce"], sources)
            self.assertIn("nodejs", with_coding)
            self.assertNotIn("npm", with_coding)
            self.assertIn("npm", self.asked(["xfce"], sources), "plain Ubuntu nodejs does not bring npm")
            # an earlier try left the source behind, and Coding tools is not chosen this time
            with open(os.path.join(sources, "nodesource.list"), "w") as fh:
                fh.write("deb https://deb.nodesource.com/node_24.x nodistro main\n")
            self.assertNotIn("npm", self.asked(["xfce"], sources))


class SlowLineTests(unittest.TestCase):
    """A download carries on from what is there, gives up on a stall (never on total time), and drops a corrupt file."""

    def setUp(self):
        import tempfile
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        for name, value in (("DEB_CACHE", os.path.join(self.dir.name, "debs")), ("APT_ARCHIVES", self.dir.name)):
            self.addCleanup(setattr, ar, name, getattr(ar, name))
            setattr(ar, name, value)
        patcher = unittest.mock.patch.object(ar.time, "sleep")
        patcher.start()
        self.addCleanup(patcher.stop)
        self.runner = ar.Runner(False, "/x/assets", os.path.join(self.dir.name, "apply.log"))
        self.deb = {"url": "https://example.test/pkg_1.0_amd64.deb", "sha256": None}

    def serve(self, answers, asked):
        def urlopen(request, timeout=None):
            asked.append(dict(request.header_items()))
            return answers.pop(0)
        return unittest.mock.patch.object(ar.urllib.request, "urlopen", urlopen)

    def test_a_cut_deb_download_carries_on_from_where_it_was(self):
        answers = [Answer(200, b"0123", {"Content-Length": "10", "ETag": '"v1"'}), Answer(206, b"456789", {"Content-Length": "6"})]
        asked, seen = [], []
        with self.serve(answers, asked):
            path = self.runner.fetch_deb(self.deb, on_bytes=seen.append)
        with open(path, "rb") as fh:
            self.assertEqual(fh.read(), b"0123456789")
        self.assertEqual((asked[1].get("Range"), asked[1].get("If-range")), ("bytes=4-", '"v1"'))
        self.assertEqual(sum(seen), 10)

    def test_a_partial_file_that_fails_the_checksum_is_thrown_away(self):
        good = ar.hashlib.sha256(b"0123456789").hexdigest()
        os.makedirs(ar.DEB_CACHE)
        part = os.path.join(ar.DEB_CACHE, "pkg_1.0_amd64.deb.part")
        with open(part, "wb") as fh:
            fh.write(b"XXXX")
        with open(part + ".tag", "w") as fh:
            fh.write('"v1"')
        answers = [Answer(206, b"456789", {"Content-Length": "6"}), Answer(200, b"0123456789", {"Content-Length": "10"})]
        asked = []
        with self.serve(answers, asked):
            self.runner.fetch_deb(dict(self.deb, sha256=good))
        self.assertNotIn("Range", asked[1])

    def test_a_trickle_is_a_stall_but_a_slow_line_is_not(self):
        import io
        clock = iter(range(0, 10000, 30))

        class Slow:
            def __init__(self, size, times):
                self.chunks = [b"x" * size] * times

            def read1(self, n):
                return self.chunks.pop() if self.chunks else b""
        with self.assertRaises(OSError):
            ar.copy_body(Slow(10, 100), io.BytesIO(), lambda c: None, clock=lambda: next(clock))
        clock = iter(range(0, 10000, 30))
        out = io.BytesIO()
        ar.copy_body(Slow(65536, 100), out, lambda c: None, clock=lambda: next(clock))  # 50 minutes, still going
        self.assertEqual(len(out.getvalue()), 6553600)

    def test_an_apt_package_download_carries_on_too(self):
        asked = []
        answers = [Answer(200, b"0123", {}), Answer(206, b"456789", {})]

        class Conn:
            def request(self, method, path, headers):
                asked.append(headers)

            def getresponse(self):
                return answers.pop(0)
        item = {"name": "a_1_all.deb", "url": "http://m/a_1_all.deb", "size": 10,
                "sha256": ar.hashlib.sha256(b"0123456789").hexdigest()}
        seen = []
        with unittest.mock.patch.object(ar.Connections, "get", return_value=(("http", "m"), Conn(), "/a")):
            ar.archive_task(item).run(seen.append)
        self.assertEqual(asked[1]["Range"], "bytes=4-")
        self.assertEqual(sum(seen), 10)

    @unittest.skipUnless(shutil.which("bash"), "bash is not installed")
    def test_the_panacea_chrome_download_resumes_and_has_no_total_time_limit(self):
        folder = self.dir.name.replace(chr(92), "/")
        here = os.path.dirname(os.path.abspath(__file__))
        # curl: cut off after 2 MB, then finishes; sleep: no real wait
        harness = """
curl() { echo "$*" >>"$D/calls"; while [ "$1" != -o ]; do shift; done
  if [ -f "$2" ]; then echo rest >>"$2"; return 0; fi
  head -c 2097152 /dev/zero >"$2"; return 28; }
sleep() { :; }
export -f curl sleep
D="$D" PM_SBX_CHROME_ROOT="$D/root" bash "$S"
"""
        env = dict(os.environ, D=folder, S=here.replace(chr(92), "/") + "/pm-sbx-chrome-arch.sh")
        env.pop("PM_SBX_CHROME_DEB", None)
        result = subprocess.run([shutil.which("bash"), "-c", "export D; " + harness], capture_output=True, text=True, env=env, timeout=60)
        with open(os.path.join(self.dir.name, "calls")) as fh:
            calls = fh.read().splitlines()
        self.assertEqual(len(calls), 2, result.stdout + result.stderr)
        self.assertIn("the Chrome download is not a package", result.stdout)
        for call in calls:
            self.assertIn("-C - ", call)
            self.assertIn("--speed-limit 1024 --speed-time 120", call)
            self.assertNotIn("--max-time", call)


if __name__ == "__main__":
    unittest.main()
