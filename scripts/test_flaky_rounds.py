import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import flaky_rounds
from flaky_rounds import Hunt
from repeat_tests import Failure

FOO, BAR = ("core", "tests::foo"), ("shoal::integration", "tests::bar")
PANICKED = Failure("test failure with exit code 101", """\
running 1 test
test tests::foo ... FAILED
thread 'tests::foo' (415442519) panicked at src/lib.rs:6:38:
left | `right`
second line
thread 'other' (1) panicked at src/other.rs:1:1:
later""")
# Stands in for nextest: each round takes the next line of $ROUNDS_FILE,
# `<exit status> <failure type, or nothing>`, and logs its busy loops. As a
# killed nextest does, it leaves no report when it exits with 137.
CARGO = """#!{python}
import json, os, subprocess, sys
args = sys.argv[1:]
if args[0] == "metadata":
    print(json.dumps(dict.fromkeys(["target_directory", "build_directory"], os.environ["TMPDIR"])))
    sys.exit()
if "--no-run" in args:
    sys.exit(int(os.environ["BUILD"]))
config = open(args[args.index("--tool-config-file") + 1].split(":", 1)[1]).read()
report = json.loads(config.split("path = ")[1])
rounds = open(os.environ["ROUNDS_FILE"]).read().splitlines()
open(os.environ["ROUNDS_FILE"], "w").write("\\n".join(rounds[1:]))
listing = subprocess.run(["ps", "-axo", "ppid=,args="], stdout=subprocess.PIPE, text=True).stdout
loops = [line for line in listing.splitlines()
         if line.split()[0] == str(os.getppid()) and "sched_setaffinity" in line]
open(os.environ["LOOPS_FILE"], "a").write(f"{{len(loops) > 0}}\\n")
status, _, kind = rounds[0].partition(" ")
failure = f'<failure type="{{kind}}"/>' if kind else ""
if kind:
    print("FAIL core a\\n  thread 'a' panicked at src/lib.rs:1:1:")
if 'status-level = "fail"' not in config:
    print("PASS core b\\n" * 100_000)
if status == "137":
    sys.exit(137)
open(report, "w").write('<testsuites><testsuite name="core"><testcase name="a">'
                        + failure + '</testcase></testsuite></testsuites>')
sys.exit(int(status))
"""


class LoadTests(unittest.TestCase):
    def test_leaves_half_the_machine_alone_where_cpus_can_be_limited(self):
        self.assertEqual(flaky_rounds.load_arguments(10, True), ["--cpus", "5", "--load", "5"])
        self.assertEqual(flaky_rounds.load_arguments(1, True), ["--cpus", "1", "--load", "1"])

    def test_runs_one_busy_loop_per_cpu_elsewhere(self):
        self.assertEqual(flaky_rounds.load_arguments(10, False), ["--load", "10"])

    def test_only_the_second_condition_is_loaded(self):
        plain, loaded = flaky_rounds.conditions(list(range(4)))
        self.assertEqual((plain.load, plain.limited), (None, None))
        self.assertGreater(loaded.load, 0)
        self.assertEqual((plain.filter, plain.build), ("all()", ["--locked"]))


class DescribeTests(unittest.TestCase):
    def test_a_panic_is_its_place_and_first_line(self):
        self.assertEqual(flaky_rounds.describe(PANICKED), "`src/lib.rs:6:38: left \\| right`")

    def test_a_timeout_says_so_with_or_without_a_panic(self):
        self.assertEqual(flaky_rounds.describe(Failure("test timeout", "running 1 test")),
                         "timed out")
        self.assertEqual(flaky_rounds.describe(Failure("test timeout", PANICKED.output)),
                         "timed out, `src/lib.rs:6:38: left \\| right`")

    def test_any_other_end_is_nextests_word_for_it(self):
        self.assertEqual(flaky_rounds.describe(Failure("test abort", "")), "test abort")


class FindingsTests(unittest.TestCase):
    def test_counts_each_tests_failures_by_condition_most_frequent_first(self):
        plain = Hunt([{}, {FOO: PANICKED}], 0)
        loaded = Hunt([{BAR: Failure("test timeout", "")},
                       {BAR: PANICKED, FOO: Failure("test abort", "")}, {BAR: PANICKED}], 0)
        self.assertEqual(flaky_rounds.findings(plain, loaded), """\
A test listed here failed on unchanged code, so it is flaky. The run log holds its output.

| Test | Failed without load | Failed under load | First failure |
| --- | --- | --- | --- |
| `shoal::integration tests::bar` | 0 of 2 | 3 of 3 | timed out |
| `core tests::foo` | 1 of 2 | 1 of 3 | `src/lib.rs:6:38: left \\| right` |
""")

    def test_says_that_no_test_failed(self):
        self.assertEqual(flaky_rounds.findings(Hunt([{}] * 5, 0), Hunt([{}] * 3, 0)),
                         "No test failed in 5 rounds without load and 3 under load.\n")

    def test_warns_of_broken_rounds_without_calling_a_test_flaky(self):
        found = flaky_rounds.findings(Hunt([{}, {}], 1), Hunt([{}, {}], 2))
        self.assertIn("> [!WARNING]\n> 3 of 4 rounds failed without a failing test", found)
        self.assertNotIn("flaky", found)

    def test_a_suite_that_fails_whole_lists_only_some_tests(self):
        long = Failure("test timeout", f"thread 'a' panicked at {'é' * 500}:\n{'|' * 500}")
        failed = {("core", f"tests::{number}::{'é' * 400}"): long for number in range(5000)}
        found = flaky_rounds.findings(Hunt([failed], 0), Hunt([failed], 0))
        self.assertEqual(found.count("| `core tests::"), 100)
        self.assertIn("4900 more tests failed.", found)


class RunTests(unittest.TestCase):
    """The whole script, beside a stand-in for nextest."""

    def run_script(self, rounds, build=0):
        """The status, log and findings of a run of two rounds each, and whether
        each round ran beside busy loops."""
        with tempfile.TemporaryDirectory() as directory:
            directory = Path(directory)
            cargo = directory / "cargo"
            cargo.write_text(CARGO.format(python=sys.executable))
            cargo.chmod(0o755)
            (directory / "rounds").write_text("\n".join(rounds))
            loops = directory / "loops"
            loops.touch()
            findings = directory / "findings.md"
            script = subprocess.run(
                [sys.executable, flaky_rounds.__file__, "--rounds", "2", "--findings",
                 str(findings)], text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                env={**os.environ, "BUILD": str(build), "ROUNDS_FILE": str(directory / "rounds"),
                     "LOOPS_FILE": str(loops), "TMPDIR": str(directory),
                     "PATH": f"{directory}{os.pathsep}{os.environ['PATH']}"})
            return script.returncode, script.stdout, findings.read_text(), loops.read_text().split()

    def test_the_second_half_of_the_rounds_runs_beside_busy_loops(self):
        status, log, findings, loops = self.run_script(["0"] * 4)
        self.assertEqual(status, 0, log)
        self.assertEqual(loops, ["False", "False", "True", "True"])
        self.assertIn("No test failed in 2 rounds without load and 2 under load.", findings)

    def test_reports_a_test_that_fails_only_under_load(self):
        status, log, findings, _ = self.run_script(["0", "0", "0", "100 test timeout"])
        self.assertEqual(status, 1, log)
        self.assertIn("| `core a` | 0 of 2 | 1 of 2 | timed out |", findings)
        self.assertIn("::group::core a: test timeout", log)

    def test_goes_on_after_a_killed_round_and_logs_the_failures_it_had_found(self):
        status, log, findings, loops = self.run_script(["137 test abort", "100", "0", "0"])
        self.assertEqual((status, len(loops)), (2, 4), log)
        self.assertIn("> 2 of 4 rounds failed without a failing test", findings)
        self.assertIn("round 1 of 2 broke: nextest exited with status 137:\nFAIL core a\n"
                      "  thread 'a' panicked at src/lib.rs:1:1:", log)

    def test_a_failed_build_breaks_every_round(self):
        status, log, findings, loops = self.run_script([], build=101)
        self.assertEqual((status, loops), (2, []), log)
        self.assertIn("> 4 of 4 rounds failed without a failing test", findings)
        self.assertIn("the build exited with status 101", log)


if __name__ == "__main__":
    unittest.main()
