import argparse
import contextlib
import io
import json
import sys
import time
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

import profile_load


class SizeTests(unittest.TestCase):
    def test_reads_a_size_by_its_unit(self):
        self.assertEqual(profile_load.size("512M"), 512 << 20)
        self.assertEqual(profile_load.size("2g"), 2 << 30)
        self.assertEqual(profile_load.size("4096"), 4096)

    def test_refuses_text_that_names_no_size(self):
        with self.assertRaises(argparse.ArgumentTypeError):
            profile_load.size("lots")


class OptionTests(unittest.TestCase):
    def test_a_relative_binary_is_found_from_any_directory(self):
        options = profile_load.parser().parse_args(
            ["--shoal", "new/shoal", "--compare-shoal", "old/shoal"])
        self.assertEqual(options.shoal, Path.cwd() / "new/shoal")
        self.assertEqual(options.compare_shoal, Path.cwd() / "old/shoal")


class SummaryTests(unittest.TestCase):
    def test_takes_the_nearest_rank_percentiles_and_the_max(self):
        values = [float(value) for value in range(100, 0, -1)]
        self.assertEqual(profile_load.summary(values),
                         {"p50": 50.0, "p95": 95.0, "p99": 99.0, "max": 100.0})

    def test_a_single_value_is_every_percentile(self):
        self.assertEqual(profile_load.summary([7.0]),
                         {"p50": 7.0, "p95": 7.0, "p99": 7.0, "max": 7.0})


class WhereTimeWentTests(unittest.TestCase):
    def test_sums_each_kind_over_the_slow_units(self):
        record = [{"kinds": [{"kind": "store_run", "ms": 80.0},
                             {"kind": "gate_wait", "ms": 20.0}]},
                  {"kinds": [{"kind": "store_run", "ms": 15.5}]}]
        kinds, count = profile_load.where_time_went(record)
        self.assertEqual(dict(kinds), {"store_run": 95.5, "gate_wait": 20.0})
        self.assertEqual(count, 2)


class HookEventTests(unittest.TestCase):
    def test_names_the_bash_call_in_the_workspace(self):
        event = json.loads(profile_load.hook_event("PreToolUse", {"path": "/w"}, "call-3"))
        self.assertEqual((event["hook_event_name"], event["tool_name"], event["tool_use_id"],
                          event["cwd"]), ("PreToolUse", "Bash", "call-3", "/w"))


class ReportComparedTests(unittest.TestCase):
    def test_shows_both_builds_failures_and_percentiles_with_the_difference(self):
        base = SimpleNamespace(name="base", label="main")
        head = SimpleNamespace(name="head", label="HEAD")
        timings = profile_load.Timings()
        timings.add(base, "list --json", 30.0, True)
        timings.add(head, "list --json", 28.5, False)
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            profile_load.report_compared(timings, base, head)
        rows = [row.split() for row in printed.getvalue().splitlines()[1:]]
        self.assertEqual(rows[0], ["list", "--json", "failed", "0", "1", "+1"])
        self.assertEqual(rows[1:], [[column, "30.0", "28.5", "-1.5"]
                                    for column in ("p50", "p95", "p99", "max")])

    def test_shows_a_call_only_one_build_ran_with_the_other_unmeasured(self):
        base = SimpleNamespace(name="base", label="main")
        head = SimpleNamespace(name="head", label="HEAD")
        timings = profile_load.Timings()
        timings.add(base, "log --follow", 1000.0, False)
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            profile_load.report_compared(timings, base, head)
        rows = [row.split() for row in printed.getvalue().splitlines()[1:]]
        self.assertEqual(rows[0], ["log", "--follow", "failed", "1", "-", "-"])
        self.assertEqual(rows[1], ["p50", "1000.0", "-", "-"])


def python_daemon():
    """A daemon whose `shoal` is this Python, so a timed call runs a script."""
    daemon = profile_load.Daemon.__new__(profile_load.Daemon)
    daemon.machine = SimpleNamespace(shoal=sys.executable, env=None, home="/")
    return daemon


class TimedTests(unittest.TestCase):
    def test_a_run_past_the_deadline_is_killed_and_fails(self):
        sleeping = ["-c", "import time; time.sleep(600)"]
        _, succeeded = python_daemon().timed(sleeping, time.monotonic())
        self.assertFalse(succeeded)

    def test_a_run_within_the_deadline_reports_its_outcome(self):
        _, succeeded = python_daemon().timed(["-c", "pass"], time.monotonic() + 600)
        self.assertTrue(succeeded)


class PauseTests(unittest.TestCase):
    def test_waits_out_the_rest_of_the_period(self):
        self.assertEqual(profile_load.pause(1.0, 10.0, 10.25, 100.0), 0.75)

    def test_never_waits_past_the_end_of_the_measurement(self):
        self.assertEqual(profile_load.pause(100.0, 10.0, 10.5, 11.0), 0.5)

    def test_a_call_that_took_its_whole_period_waits_not_at_all(self):
        self.assertEqual(profile_load.pause(1.0, 10.0, 12.0, 100.0), 0.0)


class MeasureCommandsTests(unittest.TestCase):
    def test_starts_no_call_once_the_measurement_has_ended(self):
        clock = {"now": 0.0}
        ran = []

        def build(name):
            def timed(args, until):
                ran.append(name)
                clock["now"] = until
                return 1.0, True
            return SimpleNamespace(name=name, timed=timed)

        daemons = [build("base"), build("head")]
        with mock.patch.object(profile_load.time, "monotonic", lambda: clock["now"]):
            profile_load.measure_commands(daemons, ["log --follow"], 1.0,
                                          profile_load.Timings())
        self.assertEqual(ran, ["base"])


class ReportSlowTests(unittest.TestCase):
    def test_reports_a_build_without_a_slow_record_instead_of_failing(self):
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            profile_load.report_slow(SimpleNamespace(label="main"), None)
        self.assertIn("main keeps no slow record", printed.getvalue())


class CpuTimeTests(unittest.TestCase):
    def test_reads_each_form_ps_prints(self):
        self.assertEqual(profile_load.cpu_time("01:02"), 62.0)
        self.assertEqual(profile_load.cpu_time("00:01:02.50"), 62.5)
        self.assertEqual(profile_load.cpu_time("1-00:00:01"), 86401.0)


class MessagePackTests(unittest.TestCase):
    def test_a_request_comes_back_from_its_messagepack(self):
        request = {"protocol": 297, "id": 1, "scope": None, "more": False,
                   "method": {"subscribe": {"topics": ["spaces", "threads"]}}, "at": -3}
        self.assertEqual(profile_load.unpack(profile_load.pack(request)), request)

    def test_reads_the_compact_forms_a_daemon_writes(self):
        # A fixmap of a fixstr key to a fixarray of a positive fixint and a
        # float64.
        data = b"\x81\xa4type\x92\x07\xcb\x3f\xf8" + bytes(6)
        self.assertEqual(profile_load.unpack(data), {"type": [7, 1.5]})


if __name__ == "__main__":
    unittest.main()
