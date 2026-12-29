"""Stops tests that `repeat_tests.py` runs, and continues them.

`keep` runs in a process of its own, beside the tests rather than above them.
It reads standard input until the script that started it is gone, however that
ended, then continues every process it stopped and ends the nextest run it was
told of. `announce` runs in a test's process just before the test does, so
only a process nextest started as a test is ever stopped."""
import contextlib
import json
import os
import random
import select
import signal
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path

import processes

TESTS = "tests"
STALLS = "stalls"
READ_BYTES = 1 << 16


@dataclass(frozen=True)
class Member:
    """A process, named so that no later one with its PID is taken for it."""
    pid: int
    birth: tuple

    @classmethod
    def of(cls, pid):
        """The process `pid` names, or None once it has exited."""
        birth = processes.birth(pid)
        return None if birth is None else cls(pid, birth)

    @classmethod
    def read(cls, fields):
        return cls(fields["pid"], tuple(fields["birth"]))

    def fields(self):
        return {"pid": self.pid, "birth": self.birth}


@dataclass(frozen=True)
class Pause:
    """How long to stop each test, and the span after its start, in seconds,
    in which to pick the moment."""
    seconds: float
    earliest: float
    latest: float


@dataclass(frozen=True)
class Stall:
    stopped: list
    ends: float


def stop_tree(root, stopped):
    """Stop the running processes of the test `root`, until none it started
    meanwhile is left, naming each in `stopped` before it stops."""
    while processes.alive(root):
        found = [Member.of(pid) for pid in processes.running_tree(root.pid)]
        new = [member for member in found if member is not None and member not in stopped]
        if not new:
            break
        for member in new:
            stopped.append(member)
            processes.signal_if_alive(member, signal.SIGSTOP)


def resume(stopped):
    for member in stopped:
        processes.signal_if_alive(member, signal.SIGCONT)


class Lines:
    """The whole lines read so far from a file descriptor."""

    def __init__(self, descriptor):
        self.descriptor = descriptor
        self.partial = b""

    def read(self):
        """The new messages, or None at the end of the input."""
        data = os.read(self.descriptor, READ_BYTES)
        if not data:
            return None
        *lines, self.partial = (self.partial + data).split(b"\n")
        return [json.loads(line) for line in lines]


class Keeper:
    def __init__(self, directory, pause):
        self.directory = directory
        self.pause = pause
        self.waiting = []
        self.stalls = []

    def expect(self, test):
        """Pick when to stop a test that is about to start."""
        after = random.uniform(self.pause.earliest, self.pause.latest)
        self.waiting.append((time.monotonic() + after, after, test))

    def next_event(self):
        """The seconds until a test is due to stop or continue, or None."""
        due = [due for due, _, _ in self.waiting] + [stall.ends for stall in self.stalls]
        return max(0, min(due) - time.monotonic()) if due else None

    def act(self):
        now = time.monotonic()
        for stall in [stall for stall in self.stalls if stall.ends <= now]:
            resume(stall.stopped)
            self.stalls.remove(stall)
        for entry in [entry for entry in self.waiting if entry[0] <= now]:
            self.waiting.remove(entry)
            self.stop(entry[1], entry[2])

    def stop(self, after, test):
        # Recorded first, so that `release` continues what a failure here left
        # stopped.
        stall = Stall([], time.monotonic() + self.pause.seconds)
        self.stalls.append(stall)
        stop_tree(Member.read(test), stall.stopped)
        if not stall.stopped:
            self.stalls.remove(stall)
            return
        # The test is stopped, so its round cannot end before this is written.
        with open(self.directory / STALLS, "a") as log:
            log.write(json.dumps({"binary": test["binary"], "test": test["test"],
                                  "after": after}) + "\n")

    def release(self):
        for stall in self.stalls:
            resume(stall.stopped)
        self.stalls = []


def keep(directory, pause):
    """Stop tests as they announce themselves, until standard input ends."""
    # The script's end is what ends this process: a signal meant for both must
    # not leave a test stopped.
    for number in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, signal.SIG_IGN)
    os.mkfifo(directory / TESTS)
    # Open for writing too, so that it does not end between two tests.
    tests = Lines(os.open(directory / TESTS, os.O_RDWR))
    script = Lines(sys.stdin.fileno())
    print("ready", flush=True)
    keeper, runs = Keeper(directory, pause), []
    try:
        while True:
            readable, _, _ = select.select([script.descriptor, tests.descriptor], [], [],
                                           keeper.next_event())
            if script.descriptor in readable:
                started = script.read()
                if started is None:
                    break
                runs += [Member.read(fields) for fields in started]
            if tests.descriptor in readable:
                for test in tests.read():
                    keeper.expect(test)
            keeper.act()
    finally:
        keeper.release()
        for run in runs:
            processes.signal_if_alive(run, signal.SIGTERM)


class KeeperEnded(Exception):
    """The process that stops tests ended before the script did."""

    def __init__(self):
        super().__init__("the process that stops tests has ended")


class KeeperProcess:
    """The process that runs `keep`, as the script that starts it sees it.
    Without a `pause`, it only ends the run it watches."""

    def __init__(self, directory, pause):
        self.directory = Path(directory)
        self.pause = pause
        self.read = 0

    def __enter__(self):
        pause = [] if self.pause is None else [str(self.pause.seconds), str(self.pause.earliest),
                                               str(self.pause.latest)]
        self.process = subprocess.Popen(
            [sys.executable, __file__, "keep", str(self.directory), *pause],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, start_new_session=True, text=True)
        if self.process.stdout.readline() != "ready\n":
            self.close()
            raise KeeperEnded
        return self

    def __exit__(self, *_):
        self.close()

    def close(self):
        """Continue the stopped tests and end the watched run. Return whether
        the process lived to do so."""
        with contextlib.suppress(BrokenPipeError):
            self.process.stdin.close()
        self.process.stdout.close()
        return self.process.wait() == 0

    def watch(self, pid):
        """End the nextest run `pid` when this script ends first."""
        run = Member.of(pid)
        if run is not None:
            try:
                self.process.stdin.write(json.dumps(run.fields()) + "\n")
                self.process.stdin.flush()
            except BrokenPipeError:
                raise KeeperEnded from None

    def runner(self):
        """The command nextest puts before a test's own."""
        return [sys.executable, __file__, "announce", str(self.directory)]

    def new_stalls(self):
        """When each test stopped since the last call was stopped, in seconds
        after its start, by its binary and name."""
        if self.process.poll() is not None:
            raise KeeperEnded
        try:
            lines = (self.directory / STALLS).read_text().splitlines()
        except FileNotFoundError:
            return {}
        new, self.read = lines[self.read:], len(lines)
        stalls = [json.loads(line) for line in new]
        return {(stall["binary"], stall["test"]): stall["after"] for stall in stalls}


def announce(directory, command):
    """Tell the keeper that this process is about to become a test."""
    # nextest also runs the binary to list its tests.
    if "--exact" in command:
        test = {**Member.of(os.getpid()).fields(), "binary": os.environ["NEXTEST_BINARY_ID"],
                "test": command[command.index("--exact") + 1]}
        # Fails when no keeper reads it, rather than run a test that is never
        # stopped.
        requests = os.open(directory / TESTS, os.O_WRONLY | os.O_NONBLOCK)
        os.write(requests, (json.dumps(test) + "\n").encode())
        os.close(requests)
    os.execvp(command[0], command)


if __name__ == "__main__":
    action, directory, *rest = sys.argv[1:]
    if action == "keep":
        keep(Path(directory), Pause(*map(float, rest)) if rest else None)
    else:
        announce(Path(directory), rest)
