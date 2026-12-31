#!/usr/bin/env python3
"""Repeat the tests of a nextest filter under the conditions that make them fail.

Each round runs the filter's tests once, in the `default` nextest profile. It
reports how many rounds each test failed in, with the output of each failure.

  shoal run -- python3 scripts/repeat_tests.py 'test(=queue::tests::starts)' --rounds 30

A test that fails when it gets too little CPU time fails beside busy loops,
sooner on few CPUs, which the loops then share. --cpus needs Linux:

  ... --cpus 1 --load 12

A test whose waits a stalled machine outlasts fails when its processes stop
for longer than those waits. Each round stops each test once, at a random
moment of --stall-after, so keep that span within the test's usual duration:

  ... --stall 35 --stall-after 0-0.2

The rounds share programs of their own, which other builds leave alone
(scripts/private_outputs.py).

Only processes of the tests are stopped, apart from any that left both the
test's process group and its parent. However the script ends, the busy loops
end and the stopped processes continue.

It exits with 1 when a test failed, with 2 when a round broke, and with 3 when
--stall stopped some test in no round, which leaves that test unproven."""
import argparse
import contextlib
import json
import os
import signal
import subprocess
import sys
import tempfile
import time
import xml.etree.ElementTree as ElementTree
from dataclasses import dataclass
from pathlib import Path

from private_outputs import NoOutputs, private_outputs
from stall_tests import KeeperEnded, KeeperProcess, Pause

ROOT = Path(__file__).resolve().parent.parent
PROFILE = "@tool:repeat-tests:rounds"
NEXTEST_TESTS_FAILED = 100
TEST_FAILED = 1
ROUND_BROKE = 2
NEVER_STOPPED = 3
OUTPUT_TAIL_BYTES = 100_000
# Beyond one loop per CPU, more take time only from the rest of the machine.
# On CPUs set apart for the tests, more make each test's share smaller.
LOOPS_PER_SHARED_CPU = 1
LOOPS_PER_LIMITED_CPU = 16
# Standard input ends with the script, however that ended.
BUSY_LOOP = """
import json, os, select, signal, sys
signal.signal(signal.SIGINT, signal.SIG_DFL)
if len(sys.argv) > 1:
    os.sched_setaffinity(0, json.loads(sys.argv[1]))
while not select.select([0], [], [], 0)[0]:
    for _ in range(100_000):
        pass
"""


@dataclass(frozen=True)
class Failure:
    # nextest's word for it, such as `test timeout`.
    kind: str
    output: str


@dataclass(frozen=True)
class Round:
    """Tests are named by their binary's nextest ID and their own name."""
    seconds: float
    ran: frozenset
    failures: dict
    # The seconds after its start at which each stopped test was stopped.
    stalls: dict


class BrokenRound(Exception):
    """nextest failed without a failing test to account for it."""


def usable_cpus():
    if hasattr(os, "sched_getaffinity"):
        return sorted(os.sched_getaffinity(0))
    return list(range(os.cpu_count()))


def span(text):
    """The seconds `text` names: one moment, or the first and last of a span."""
    first, _, last = text.partition("-")
    try:
        earliest, latest = float(first), float(last or first)
    except ValueError:
        raise argparse.ArgumentTypeError(f"{text!r} is not SECONDS or SECONDS-SECONDS") from None
    if latest < earliest:
        raise argparse.ArgumentTypeError(f"{text!r} ends before it starts")
    return earliest, latest


def positive(kind):
    def parse(text):
        value = kind(text)
        if not value > 0:
            raise argparse.ArgumentTypeError(f"{text} is not above 0")
        return value
    parse.__name__ = kind.__name__
    return parse


def parse(argv, cpus):
    """The options of `argv` on a machine whose usable CPUs are `cpus`."""
    if "--" in argv:
        end = argv.index("--")
        argv, build = argv[:end], argv[end + 1:]
    else:
        build = []
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter,
        usage="%(prog)s FILTER [options] [-- NEXTEST ARGUMENTS]",
        epilog="Arguments after -- go to each `cargo nextest run`, such as `-p shoal-core`.")
    parser.add_argument("filter", metavar="FILTER", help="the nextest filterset of the tests")
    parser.add_argument("--rounds", type=positive(int), default=10, metavar="N",
                        help="how often to run the tests (default: 10)")
    parser.add_argument("--jobs", type=positive(int), metavar="N", help="tests run at once")
    parser.add_argument("--load", type=positive(int), metavar="N",
                        help="busy loops to run beside the tests: at most "
                        f"{LOOPS_PER_SHARED_CPU} per CPU of the machine, or "
                        f"{LOOPS_PER_LIMITED_CPU} per CPU of --cpus")
    parser.add_argument("--cpus", type=positive(int), metavar="N",
                        help="run the tests and the busy loops on only N CPUs")
    parser.add_argument("--stall", type=positive(float), metavar="SECONDS",
                        help="how long to stop each test's processes")
    parser.add_argument("--stall-after", type=span, metavar="FROM[-TO]",
                        help="when to stop a test, in seconds after its start (default: 0-0.2)")
    options = parser.parse_args(argv)
    options.build = build
    if options.cpus and not hasattr(os, "sched_setaffinity"):
        parser.error("--cpus needs Linux: this system cannot limit a process to some CPUs")
    if options.cpus and options.cpus > len(cpus):
        parser.error(f"--cpus is more than the {len(cpus)} CPUs this process may use")
    most = (options.cpus * LOOPS_PER_LIMITED_CPU if options.cpus
            else len(cpus) * LOOPS_PER_SHARED_CPU)
    if options.load and options.load > most:
        parser.error(f"--load is more than the {most} busy loops allowed here")
    if options.stall_after and not options.stall:
        parser.error("--stall-after needs --stall")
    options.pause = options.stall and Pause(options.stall, *(options.stall_after or (0, 0.2)))
    options.limited = cpus[-options.cpus:] if options.cpus else None
    return options


@contextlib.contextmanager
def busy_loops(count, cpus):
    """Run `count` busy loops, on `cpus` alone unless it is None."""
    limit = [] if cpus is None else [json.dumps(cpus)]
    loops = []
    try:
        for _ in range(count):
            loops.append(subprocess.Popen([sys.executable, "-c", BUSY_LOOP, *limit],
                                          stdin=subprocess.PIPE))
        yield loops
    finally:
        for loop in loops:
            loop.kill()
            loop.wait()
            loop.stdin.close()


def check_running(loops):
    if any(loop.poll() is not None for loop in loops):
        raise BrokenRound("a busy loop ended before the tests did")


class Nextest:
    """Runs the filter's tests with `options` in `outputs`, writing its report
    in `directory`."""

    def __init__(self, options, outputs, directory, keeper):
        self.options = options
        self.outputs = outputs
        self.keeper = keeper
        self.report = directory / "junit.xml"
        self.config = directory / "nextest.toml"
        name = json.dumps(PROFILE)
        # A killed nextest leaves no report, only its output, which passed
        # tests would crowd the failures out of.
        self.config.write_text(f"[profile.{name}]\nfail-fast = false\nstatus-level = \"fail\"\n"
                               f"[profile.{name}.junit]\npath = {json.dumps(str(self.report))}\n")

    def build(self):
        """Build the tests, so that no round spends its load on it."""
        status = self.finish(["cargo", "nextest", "run", "--no-run", *self.outputs.arguments],
                             None, None)
        if status != 0:
            raise BrokenRound(f"the build exited with status {status}")

    def round(self):
        self.report.unlink(missing_ok=True)
        started = time.monotonic()
        with tempfile.TemporaryFile() as output:
            status = self.finish(self.command(), output, self.options.limited)
            seconds = time.monotonic() - started
            ran, failures = (read_report(self.report.read_text()) if self.report.exists()
                             else (frozenset(), {}))
            if status not in (0, NEXTEST_TESTS_FAILED) or (status != 0) != bool(failures):
                raise BrokenRound(f"nextest exited with status {status}:\n{tail(output)}")
        return Round(seconds, ran, failures, self.keeper.new_stalls())

    def command(self):
        command = ["cargo", "nextest", "run", "--tool-config-file", f"repeat-tests:{self.config}",
                   "--profile", PROFILE, "-E", self.options.filter, *self.outputs.arguments]
        if self.options.jobs:
            command += ["--test-threads", str(self.options.jobs)]
        if self.options.pause:
            command += ["--config",
                        f"target.'cfg(all())'.runner={json.dumps(self.keeper.runner())}"]
        return command

    def finish(self, command, output, cpus):
        """The exit status of `command`, which ends when this script does."""
        limit = None if cpus is None else lambda: os.sched_setaffinity(0, cpus)
        process = subprocess.Popen(command, cwd=ROOT, stdin=subprocess.DEVNULL, stdout=output,
                                   stderr=output and subprocess.STDOUT, preexec_fn=limit,
                                   pass_fds=[self.outputs.lock])
        try:
            self.keeper.watch(process.pid)
            return process.wait()
        except BaseException:
            # The keeper continues stopped tests first, which nextest waits for.
            if not self.keeper.close():
                process.terminate()
            process.wait()
            raise


def tail(output):
    size = output.seek(0, os.SEEK_END)
    output.seek(max(0, size - OUTPUT_TAIL_BYTES))
    return output.read().decode(errors="replace")


def read_report(xml):
    """The tests a JUnit report of nextest names, and the failures among them."""
    ran, failures = set(), {}
    for suite in ElementTree.fromstring(xml).iter("testsuite"):
        for case in suite.iter("testcase"):
            test = (suite.get("name"), case.get("name"))
            ran.add(test)
            for failure in [*case.findall("failure"), *case.findall("error")]:
                output = "\n".join(text.strip("\n") for text in
                                   (case.findtext("system-out"), case.findtext("system-err"))
                                   if text and text.strip())
                failures[test] = Failure(failure.get("type"), output or failure.text or "")
    return frozenset(ran), failures


def round_line(number, total, done):
    failed = f"{len(done.failures)} of {len(done.ran)} tests failed"
    stopped = f", {len(done.stalls)} stopped" if done.stalls else ""
    names = "".join(f"\n  {' '.join(test)}" for test in sorted(done.failures))
    return f"round {number} of {total}: {failed}{stopped} in {done.seconds:.1f} s{names}"


def summary(rounds, stall):
    """How many of `rounds` each test failed in, with each failure's output.
    `stall` is the seconds each stopped test was stopped for, or None."""
    lines = []
    for test in sorted({test for done in rounds for test in done.failures}):
        failed = [(number, done) for number, done in enumerate(rounds, 1) if test in done.failures]
        lines.append(f"\n{' '.join(test)} failed in {len(failed)} of {len(rounds)} rounds")
        for number, done in failed:
            failure = done.failures[test]
            stopped = (f", stopped after {done.stalls[test]:.2f} s for {stall:g} s"
                       if test in done.stalls else "")
            lines.append(f"  round {number}, {failure.kind}{stopped}:")
            lines += [f"    {line}" for line in failure.output.splitlines()]
    if not lines:
        lines = [f"\nno test failed in {len(rounds)} rounds"]
    if stall:
        lines.append("\nrounds in which each test was stopped:")
        for test in sorted({test for done in rounds for test in done.ran}):
            lines.append(f"  {sum(test in done.stalls for done in rounds)} of {len(rounds)} "
                         f" {' '.join(test)}")
    return "\n".join(lines)


def exit_status(rounds, stall):
    if any(done.failures for done in rounds):
        return TEST_FAILED
    return NEVER_STOPPED if stall and never_stopped(rounds) else 0


def never_stopped(rounds):
    ran = {test for done in rounds for test in done.ran}
    return ran - {test for done in rounds for test in done.stalls}


def run_rounds(nextest, options):
    rounds = []
    try:
        with busy_loops(options.load or 0, options.limited) as loops:
            for number in range(1, options.rounds + 1):
                rounds.append(nextest.round())
                print(round_line(number, options.rounds, rounds[-1]), flush=True)
                check_running(loops)
    finally:
        if rounds:
            print(summary(rounds, options.stall), flush=True)
    return rounds


def stop_on_signals():
    """Make a signal that ends this script unwind it, as Ctrl-C does."""
    for number in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, lambda number, _: sys.exit(128 + number))


def main(argv):
    options = parse(argv, usable_cpus())
    stop_on_signals()
    try:
        with tempfile.TemporaryDirectory(prefix="repeat-tests-") as directory, \
                private_outputs(options.build, ROOT) as outputs, \
                KeeperProcess(directory, options.pause) as keeper:
            nextest = Nextest(options, outputs, Path(directory), keeper)
            nextest.build()
            rounds = run_rounds(nextest, options)
    except (BrokenRound, KeeperEnded, NoOutputs) as broken:
        print(broken, file=sys.stderr)
        return ROUND_BROKE
    status = exit_status(rounds, options.stall)
    if status == NEVER_STOPPED:
        print(f"{len(never_stopped(rounds))} tests were stopped in no round: each ended before "
              "its moment of --stall-after", file=sys.stderr)
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
