import contextlib
import io
import os
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

import repeat_tests
from repeat_tests import Failure, Round

# A generous hang guard for what a test waits on.
WAIT_SECONDS = 60
FOO, BAR = ("core", "tests::foo"), ("core", "tests::bar")
REPORT = """<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="nextest-run" tests="3" failures="2" errors="0">
  <testsuite name="core" tests="2" failures="1">
    <testcase name="tests::foo" classname="core" time="0.1">
      <failure type="test failure with exit code 101">assertion failed</failure>
      <system-out>running 1 test
</system-out>
      <system-err>thread 'tests::foo' panicked</system-err>
    </testcase>
    <testcase name="tests::bar" classname="core" time="0.1"/>
  </testsuite>
  <testsuite name="daemon::integration" tests="1" failures="1">
    <testcase name="waits" classname="daemon::integration" time="600">
      <failure type="test timeout"/>
    </testcase>
  </testsuite>
</testsuites>
"""
# Stands in for nextest: runs one test, the shell script $TEST names, through
# the runner it is given, and writes its report where it is told.
CARGO = """#!{python}
import json, os, subprocess, sys
args = sys.argv[1:]
if args[0] == "metadata":
    print(json.dumps(dict.fromkeys(["target_directory", "build_directory"], os.environ["TMPDIR"])))
    sys.exit()
if "--no-run" in args:
    sys.exit(int(os.environ.get("BUILD", 0)))
def value(flag):
    return args[args.index(flag) + 1] if flag in args else None
config = value("--tool-config-file").split(":", 1)[1]
report = json.loads(open(config).read().split("path = ")[1])
runner = next((json.loads(arg.rsplit("runner=", 1)[1]) for arg in args if "runner=" in arg), [])
test = subprocess.run([*runner, "/bin/sh", "-c", os.environ["TEST"], "--exact", "a"],
                      env={{**os.environ, "NEXTEST_BINARY_ID": "core"}}, start_new_session=True)
if test.returncode == 9:
    sys.exit("no report")
failure = '<failure type="test failure"/>' if test.returncode else ""
open(report, "w").write('<testsuites><testsuite name="core"><testcase name="a">'
                        + failure + '</testcase></testsuite></testsuites>')
sys.exit(100 if test.returncode else 0)
"""


class ParseTests(unittest.TestCase):
    def refused(self, argv, reason, cpus=range(4)):
        errors = io.StringIO()
        with contextlib.redirect_stderr(errors), self.assertRaises(SystemExit) as exit_:
            repeat_tests.parse(argv, list(cpus))
        self.assertEqual(exit_.exception.code, 2)
        self.assertIn(reason, errors.getvalue())

    def test_arguments_after_two_dashes_go_to_nextest(self):
        options = repeat_tests.parse(["test(a)", "--rounds", "3", "--", "-p", "core"], [0])
        self.assertEqual((options.filter, options.rounds, options.build),
                         ("test(a)", 3, ["-p", "core"]))

    def test_load_is_bounded_by_the_machine(self):
        self.assertEqual(repeat_tests.parse(["a", "--load", "4"], [0, 1, 2, 3]).load, 4)
        self.refused(["a", "--load", "5"], "more than the 4 busy loops")

    @unittest.skipUnless(hasattr(os, "sched_setaffinity"), "only Linux limits CPUs")
    def test_limited_cpus_take_more_load_and_are_among_the_usable_ones(self):
        options = repeat_tests.parse(["a", "--cpus", "1", "--load", "16"], [2, 3, 5])
        self.assertEqual(options.limited, [5])
        self.refused(["a", "--cpus", "1", "--load", "17"], "more than the 16 busy loops")
        self.refused(["a", "--cpus", "5"], "more than the 4 CPUs")

    def test_a_stall_falls_in_the_given_span(self):
        def pause(*argv):
            found = repeat_tests.parse(["a", *argv], [0]).pause
            return found and (found.seconds, found.earliest, found.latest)
        self.assertIsNone(pause())
        self.assertEqual(pause("--stall", "35"), (35, 0, 0.2))
        self.assertEqual(pause("--stall", "35", "--stall-after", "1.5"), (35, 1.5, 1.5))
        self.assertEqual(pause("--stall", "35", "--stall-after", "1-2"), (35, 1, 2))

    def test_refuses_what_names_no_run(self):
        self.refused(["a", "--stall-after", "1"], "--stall-after needs --stall")
        self.refused(["a", "--stall", "1", "--stall-after", "2-1"], "ends before it starts")
        self.refused(["a", "--stall", "1", "--stall-after", "soon"], "is not SECONDS")
        self.refused(["a", "--rounds", "0"], "is not above 0")


class ReadReportTests(unittest.TestCase):
    def test_names_the_tests_that_ran_and_how_some_failed(self):
        ran, failures = repeat_tests.read_report(REPORT)
        waits = ("daemon::integration", "waits")
        self.assertEqual(ran, {FOO, BAR, waits})
        self.assertEqual(failures, {
            FOO: Failure("test failure with exit code 101",
                         "running 1 test\nthread 'tests::foo' panicked"),
            waits: Failure("test timeout", "")})


class SummaryTests(unittest.TestCase):
    def test_gives_each_tests_failed_rounds_with_their_output(self):
        rounds = [Round(1, frozenset({FOO, BAR}), {}, {FOO: 0.1}),
                  Round(1, frozenset({FOO, BAR}), {FOO: Failure("test failure", "one\ntwo")},
                        {FOO: 0.123}),
                  Round(1, frozenset({FOO, BAR}), {FOO: Failure("test timeout", "")}, {})]
        self.assertEqual(repeat_tests.summary(rounds, 35).strip(), """\
core tests::foo failed in 2 of 3 rounds
  round 2, test failure, stopped after 0.12 s for 35 s:
    one
    two
  round 3, test timeout:

rounds in which each test was stopped:
  0 of 3  core tests::bar
  2 of 3  core tests::foo""")

    def test_says_that_no_test_failed(self):
        rounds = [Round(1, frozenset({FOO}), {}, {})] * 2
        self.assertEqual(repeat_tests.summary(rounds, None).strip(), "no test failed in 2 rounds")


class ExitStatusTests(unittest.TestCase):
    def test_a_test_that_was_never_stopped_is_unproven(self):
        passed = Round(1, frozenset({FOO}), {}, {})
        stopped = Round(1, frozenset({FOO}), {}, {FOO: 0.1})
        failed = Round(1, frozenset({FOO}), {FOO: Failure("test failure", "")}, {})
        self.assertEqual(repeat_tests.exit_status([passed], None), 0)
        self.assertEqual(repeat_tests.exit_status([passed, stopped], 35), 0)
        self.assertEqual(repeat_tests.exit_status([passed, passed], 35), 3)
        beside = Round(1, frozenset({FOO, BAR}), {}, {FOO: 0.1})
        self.assertEqual(repeat_tests.exit_status([beside, beside], 35), 3)
        self.assertEqual(repeat_tests.exit_status([passed, failed], 35), 1)


class RunTests(unittest.TestCase):
    """The whole script, beside a stand-in for nextest."""

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.directory = Path(directory.name)
        cargo = self.directory / "cargo"
        cargo.write_text(CARGO.format(python=sys.executable))
        cargo.chmod(0o755)

    def start(self, test, *arguments, **env):
        script = subprocess.Popen(
            [sys.executable, repeat_tests.__file__, "a", *arguments], text=True,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True,
            env={**os.environ, "TEST": test, "TMPDIR": str(self.directory),
                 "PATH": f"{self.directory}{os.pathsep}{os.environ['PATH']}", **env})
        self.addCleanup(script.stdout.close)
        self.addCleanup(script.wait)
        self.addCleanup(script.kill)
        return script

    def run_script(self, test, *arguments, **env):
        script = self.start(test, *arguments, **env)
        output, _ = script.communicate(timeout=WAIT_SECONDS)
        return script.returncode, output

    def until(self, condition, waited_for):
        deadline = time.monotonic() + WAIT_SECONDS
        while not condition():
            self.assertLess(time.monotonic(), deadline, f"{waited_for} never happened")
            time.sleep(0.02)

    def test_reports_the_rounds_a_test_failed_in(self):
        runs = self.directory / "runs"
        status, output = self.run_script(
            f"echo >> '{runs}'; [ $(wc -l < '{runs}') -ne 2 ]", "--rounds", "3", "--load", "1")
        self.assertEqual(status, 1, output)
        self.assertIn("core a failed in 1 of 3 rounds\n  round 2, test failure:", output)

    def test_passes_when_every_round_did(self):
        status, output = self.run_script("exit 0", "--rounds", "2")
        self.assertEqual(status, 0, output)
        self.assertIn("no test failed in 2 rounds", output)

    def test_a_run_without_a_report_or_a_build_breaks(self):
        status, output = self.run_script("exit 9", "--rounds", "2")
        self.assertEqual((status, "no report" in output), (2, True), output)
        status, output = self.run_script("exit 0", BUILD="101")
        self.assertEqual((status, "the build exited with status 101" in output), (2, True), output)

    def test_says_when_a_failed_test_was_stopped(self):
        # The test goes on until its stop is recorded, then fails.
        test = 'until cat "$TMPDIR"/repeat-tests-*/stalls 2>/dev/null; do sleep 0.05; done; exit 1'
        status, output = self.run_script(test, "--rounds", "1", "--stall", "0.3",
                                         "--stall-after", "0.1")
        self.assertEqual(status, 1, output)
        self.assertIn("round 1, test failure, stopped after 0.10 s for 0.3 s:", output)
        self.assertIn("1 of 1  core a", output)

    def ended(self, number):
        """Send `number` to a script whose test is stopped beside a busy loop,
        and wait until what it started is gone."""
        script = self.start("exec sleep 300", "--load", "1", "--stall", "3600",
                            "--stall-after", "0")
        self.until(lambda: self.stopped_tests(script.pid), "the stop")
        (test,) = self.stopped_tests(script.pid)
        self.addCleanup(self.kill, test)
        started = self.children(script.pid)
        # The keeper, the busy loop and nextest.
        self.assertEqual(len(started), 3)

        script.send_signal(number)
        script.wait(WAIT_SECONDS)

        self.until(lambda: not self.running(started), "the end of what the script started")
        self.assertIn(test, self.running([test]))
        self.assertFalse(self.states()[test][1].startswith("T"))

    def children(self, parent):
        return [pid for pid, (found, _) in self.states().items() if found == parent]

    def stopped_tests(self, script):
        """The stopped processes that nextest, a child of `script`, started."""
        states = self.states()
        return [pid for pid, (parent, state) in states.items()
                if state.startswith("T") and states.get(parent, (0, ""))[0] == script]

    @staticmethod
    def kill(pid):
        with contextlib.suppress(ProcessLookupError):
            os.kill(pid, signal.SIGKILL)

    @staticmethod
    def states():
        """Each process's parent and `ps` state, by its PID."""
        listing = subprocess.run(["ps", "-axo", "pid=,ppid=,stat="], stdout=subprocess.PIPE,
                                 text=True, check=True).stdout
        rows = (line.split() for line in listing.splitlines())
        return {int(pid): (int(parent), state) for pid, parent, state in rows}

    def running(self, pids):
        states = self.states()
        return [pid for pid in pids if pid in states and not states[pid][1].startswith("Z")]

    def test_a_killed_script_ends_its_load_and_continues_the_test(self):
        self.ended(signal.SIGKILL)

    def test_a_terminated_script_ends_its_load_and_continues_the_test(self):
        self.ended(signal.SIGTERM)


if __name__ == "__main__":
    unittest.main()
