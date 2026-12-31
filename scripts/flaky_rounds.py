#!/usr/bin/env python3
"""Repeat the whole test suite to find flaky tests, half the rounds under load,
and write this platform's section of the flaky test report.

  python3 scripts/flaky_rounds.py --rounds 5 --section section.md

Each condition gets --rounds rounds. A loaded round runs one busy loop per CPU
of the tests. On Linux the tests and the loops share half the CPUs, which
leaves the rest of the machine alone.

The log holds each failure's output. It exits with 1 when a test failed, and
with 2 when a round broke. The section is written either way."""
import argparse
import os
import platform
import re
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

import repeat_tests
from private_outputs import NoOutputs, private_outputs
from repeat_tests import BrokenRound, Nextest
from stall_tests import KeeperEnded, KeeperProcess

PLATFORMS = {"Darwin": "macOS"}
TIMED_OUT = "test timeout"
# The section passes between jobs in an environment variable, which Linux
# limits to 128 KiB.
LISTED_TESTS = 100
NEXTEST_ARGUMENTS = ["--locked"]
NAME_LENGTH = 300
FAILURE_LENGTH = 200
LOGGED_LINES = 200
PANIC = re.compile(r"^ *thread .* panicked at (.*?):?\n(.*)", re.MULTILINE)


@dataclass(frozen=True)
class Hunt:
    """The rounds of one condition: each round's failures by test, and how
    many of the rounds broke."""
    failures: list
    broken: int

    def failed(self, test):
        return f"{sum(test in failed for failed in self.failures)} of {len(self.failures)}"


def load_arguments(cpus, limits_cpus):
    """The options of `repeat_tests.py` for a loaded round on `cpus` CPUs."""
    if limits_cpus:
        half = str(max(1, cpus // 2))
        return ["--cpus", half, "--load", half]
    return ["--load", str(cpus)]


def conditions(cpus):
    """The options of a plain and of a loaded round."""
    load = load_arguments(len(cpus), hasattr(os, "sched_setaffinity"))
    return [repeat_tests.parse(["all()", *arguments, "--", *NEXTEST_ARGUMENTS], cpus)
            for arguments in ([], load)]


def hunt(nextest, rounds):
    """Run `rounds` rounds, going on after one that broke."""
    options = nextest.options
    failures, broken = [], 0
    print(f"==> {rounds} rounds {'under load' if options.load else 'without load'}", flush=True)
    for number in range(1, rounds + 1):
        try:
            with repeat_tests.busy_loops(options.load or 0, options.limited) as loops:
                done = nextest.round()
                failures.append(done.failures)
                print(repeat_tests.round_line(number, rounds, done), flush=True)
                repeat_tests.check_running(loops)
        except (BrokenRound, KeeperEnded) as reason:
            broken += 1
            if len(failures) < number:
                failures.append({})
            print(f"round {number} of {rounds} broke: {reason}", flush=True)
        log_failures(failures[-1])
    return Hunt(failures, broken)


def log_failures(failures):
    for test, failure in sorted(failures.items()):
        lines = failure.output.splitlines()
        print(f"::group::{' '.join(test)}: {failure.kind}")
        print("\n".join(lines[:LOGGED_LINES]))
        if len(lines) > LOGGED_LINES:
            print("[output truncated]")
        print("::endgroup::", flush=True)


def describe(failure):
    """A failure in a table cell: whether the test timed out, and its first
    panic, or else nextest's word for how it ended."""
    panic = PANIC.search(failure.output)
    words = [failure.kind] if panic is None else []
    if failure.kind == TIMED_OUT:
        words = ["timed out"]
    if panic is not None:
        words.append(code(f"{panic[1]}: {panic[2].strip()}", FAILURE_LENGTH))
    return ", ".join(words)


def code(text, length):
    """`text` as code in a table cell, cut to `length` characters."""
    text = text.replace("`", "")[:length].replace("|", "\\|")
    return f"`{text}`"


def section(name, plain, loaded):
    """The report's section on the platform `name`."""
    rounds = len(plain.failures) + len(loaded.failures)
    lines = [f"### {name}", ""]
    if broken := plain.broken + loaded.broken:
        lines += ["> [!WARNING]",
                  f"> {broken} of {rounds} rounds failed without a failing test to account for it: "
                  "the build broke, or nextest itself failed or was stopped. The run log says why.",
                  ""]
    first = {}
    for failed in plain.failures + loaded.failures:
        first = {**failed, **first}
    if not first:
        return "\n".join([*lines, f"No test failed in {len(plain.failures)} rounds without load "
                                  f"and {len(loaded.failures)} under load.", ""])
    lines += ["| Test | Failed without load | Failed under load | First failure |",
              "| --- | --- | --- | --- |"]
    tests = sorted(first, key=lambda test: (-sum(test in failed for failed in
                                                 plain.failures + loaded.failures), test))
    lines += [f"| {code(' '.join(test), NAME_LENGTH)} | {plain.failed(test)} | "
              f"{loaded.failed(test)} | {describe(first[test])} |" for test in tests[:LISTED_TESTS]]
    if len(tests) > LISTED_TESTS:
        lines += ["", f"{len(tests) - LISTED_TESTS} more tests failed. The run log names them."]
    return "\n".join([*lines, ""])


def exit_status(hunts):
    if any(found.broken for found in hunts):
        return repeat_tests.ROUND_BROKE
    return repeat_tests.TEST_FAILED if any(any(found.failures) for found in hunts) else 0


def run(rounds, directory):
    options = conditions(repeat_tests.usable_cpus())
    try:
        with private_outputs(NEXTEST_ARGUMENTS, repeat_tests.ROOT) as outputs, \
                KeeperProcess(directory, None) as keeper:
            runs = [Nextest(condition, outputs, Path(directory), keeper) for condition in options]
            runs[0].build()
            return [hunt(nextest, rounds) for nextest in runs]
    except (BrokenRound, NoOutputs) as reason:
        print(reason, flush=True)
        return [Hunt([{}] * rounds, rounds) for _ in options]


def main(argv):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--rounds", type=repeat_tests.positive(int), required=True, metavar="N",
                        help="how many rounds to run without load, and how many under load")
    parser.add_argument("--section", type=Path, required=True, metavar="FILE",
                        help="where to write this platform's section of the report")
    options = parser.parse_args(argv)
    repeat_tests.stop_on_signals()
    with tempfile.TemporaryDirectory(prefix="flaky-rounds-") as directory:
        hunts = run(options.rounds, directory)
    system = platform.system()
    options.section.write_text(section(PLATFORMS.get(system, system), *hunts))
    return exit_status(hunts)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
