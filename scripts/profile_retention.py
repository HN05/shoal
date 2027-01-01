#!/usr/bin/env python3
"""Measure the heap memory and threads a Shoal daemon keeps after bursts.

Starts a foreground daemon per --shoal in a sandbox of its own, as
profile_load.py does, and sends each the same requests over its socket. A
cycle has three phases: a burst of --requests from --clients at once, --light
seconds of --rate requests a second, and --quiet seconds of none. It samples
the daemon with profile_pages.py at the end of each phase. Sizes are MiB.

  python3 scripts/profile_retention.py --shoal before=PATH --shoal after=PATH

--rate 0 is the control, where only the daemon's own background work runs.
Give --shoal a static musl build. It needs Linux."""
import argparse
import collections
import itertools
import os
import socket
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import profile_load
import profile_pages
from profile_shoal import IDENTITY, fixture_repository
from sandbox import ROOT
from sandbox_hub import Machine

BODY_BYTES = 900
# The async workers of a daemon on a machine with four CPUs.
WORKERS = 4


def kind(answer):
    """The `type` of a response. It comes before the data, which can be too
    large to decode for every request of a burst."""
    if answer[0] & 0xf0 != 0x80:
        raise ValueError("the response is no small map")
    fields, at = answer[0] & 0x0f, 1
    for _ in range(fields):
        key, at = profile_load.unpack_at(answer, at)
        value, at = profile_load.unpack_at(answer, at)
        if key == "type":
            return value
    raise ValueError("the response has no type")


class Target:
    """A sandboxed daemon and the requests it is sent."""

    def __init__(self, name, shoal, sandbox, environment):
        self.name = name
        self.machine = Machine(name, sandbox / name, shoal, IDENTITY)
        self.machine.env.update({"TOKIO_WORKER_THREADS": str(WORKERS), **environment})
        self.group = profile_load.Group()
        self.process = None
        self.protocol = None
        self.spaces = []

    def start(self):
        log = open(self.machine.log_path, "w")
        self.process = self.group.popen([str(self.machine.shoal), "daemon", "run"],
                                        env=self.machine.env, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        self.machine.wait_for_daemon(self.process)
        self.protocol = self.find_protocol()

    def find_protocol(self):
        """The version the daemon speaks, which its refusal of another names."""
        self.protocol = 0
        return profile_load.unpack(self.answer("status"))["protocol"]

    def prepare(self, spaces, threads):
        self.machine.register(fixture_repository(self.machine), "project")
        for number in range(spaces):
            self.spaces.append(self.machine.create_workspace("project", f"space-{number}")["number"])
        for number in range(threads):
            space = self.spaces[number % len(self.spaces)]
            self.request({"open_thread": {
                "name": f"load {number}", "body": "x" * BODY_BYTES, "to": str(space),
                "written_in": {"here": str(self.machine.home)}}})

    def mix(self, number):
        """The `number`th request of the workload: mostly reads, as commands
        and apps send, with a write in every eight that
        replaces a value, so the live records stay the same."""
        space = self.spaces[number // 8 % len(self.spaces)]
        return (
            {"list_spaces_everywhere": {"here": True, "question": "read", "hidden": "shown"}},
            {"view_overview": {"selector": f"s{space}"}},
            {"show_thread": {"thread": {"space_number": space, "item": 1, "number": f"{space}.1"}}},
            {"space_log": {"space": str(space), "filter": "entries", "limit": 50}},
            {"list_threads": {"space": str(space), "state": "open"}},
            {"status_lines": {"selectors": [f"s{space}"], "page": {"limit": 20}}},
            {"list_alerts": {"to": "user", "unread_only": False, "limit": 50}},
            {"set_progress": {"space": str(space), "change": {"status": f"step {number}"}}},
        )[number % 8]

    def request(self, method):
        """Milliseconds the daemon took to answer `method` in full."""
        began = time.perf_counter()
        answer = self.answer(method)
        took = (time.perf_counter() - began) * 1000
        if kind(answer) == "error":
            sys.exit(f"{self.name} refused {next(iter(method))}: "
                     f"{profile_load.unpack(answer)['data']}")
        return took

    def answer(self, method):
        payload = profile_load.pack({"protocol": self.protocol, "id": 1, "method": method,
                                     "scope": None})
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
            connection.settimeout(60)
            connection.connect(str(Path(self.machine.env["SHOAL_STATE_DIR"]) / "daemon.sock"))
            connection.sendall(len(payload).to_bytes(4, "big") + payload)
            return profile_load.read_frame(connection)

    def sample(self):
        return profile_pages.sample(self.process.pid)

    def cpu(self):
        fields = Path(f"/proc/{self.process.pid}/stat").read_text().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")

    def records(self):
        """How many records the store holds, and the bytes of their JSON."""
        lines = self.machine.run(["daemon", "dump", "--records"], check=True).stdout.splitlines()
        return len(lines) - 1, sum(map(len, lines[1:]))

    def stop(self):
        began = time.monotonic()
        self.machine.run(["daemon", "stop"])
        self.process.wait()
        return time.monotonic() - began


def burst(target, numbers, clients):
    with ThreadPoolExecutor(clients) as pool:
        return list(pool.map(lambda number: target.request(target.mix(number)), numbers))


def light(target, numbers, rate, seconds):
    until, taken = time.monotonic() + seconds, []
    for due in itertools.count():
        at = until - seconds + due / rate
        if at >= until:
            return taken
        time.sleep(max(0, at - time.monotonic()))
        taken.append(target.request(target.mix(next(numbers))))


def phases(options, numbers):
    yield "burst", lambda target: burst(
        target, list(itertools.islice(numbers, options.requests)), options.clients)
    if options.rate:
        yield "light", lambda target: light(target, numbers, options.rate, options.light)
    else:
        yield "no traffic", lambda target: time.sleep(options.light)
    yield "quiet", lambda target: time.sleep(options.quiet)


def measured(target, work):
    """The latencies, seconds and CPU seconds of `work`, and a sample at its end."""
    cpu, began = target.cpu(), time.monotonic()
    taken = work(target) or []
    seconds = time.monotonic() - began
    return taken, seconds, target.cpu() - cpu, target.sample()


def shown_latency(taken):
    percentiles = profile_load.summary(taken).items()
    return f"n={len(taken)} " + " ".join(f"{name}={value:.1f}" for name, value in percentiles) + "ms"


def line(target, cycle, phase, result):
    taken, seconds, cpu, found = result
    text = f"{target.name:<8} {cycle} {phase:<10} {seconds:5.1f}s cpu={cpu:.2f}s "
    if taken:
        text += f"rate={len(taken) / seconds:.0f}/s {shown_latency(taken)} "
    return text + profile_pages.shown(found)


def drive(target, options):
    numbers, latencies = itertools.count(), collections.defaultdict(list)
    print(line(target, 0, "start", ([], 0, 0, target.sample())), flush=True)
    for cycle in range(1, options.cycles + 1):
        for phase, work in phases(options, numbers):
            result = measured(target, work)
            latencies[phase] += result[0]
            print(line(target, cycle, phase, result), flush=True)
    for phase, taken in latencies.items():
        if taken:
            print(f"{target.name:<8} every {phase}: {shown_latency(taken)}", flush=True)


def run(options, sandbox):
    targets = [Target(name, path, sandbox, environment)
               for name, path, environment in options.shoal]
    try:
        with ThreadPoolExecutor(len(targets)) as pool:
            def whole(target):
                target.start()
                target.prepare(options.spaces, options.threads)
                drive(target, options)
                print(f"{target.name:<8} records={target.records()}", flush=True)
                print(f"{target.name:<8} stopped in {target.stop():.1f}s", flush=True)
            list(pool.map(whole, targets))
    finally:
        for target in targets:
            target.group.stop()
            if target.process:
                target.process.wait()
            if options.keep_log:
                print(target.machine.log_path.read_text()[-2000:])
            target.machine.remove()


def build_argument(text):
    """NAME=PATH, with `,VARIABLE=VALUE` for the daemon's environment."""
    named, *environment = text.split(",")
    name, _, path = named.partition("=")
    if not name or not Path(path).is_file():
        raise argparse.ArgumentTypeError(f"expected NAME=PATH of a shoal binary, got {text}")
    return name, Path(path).resolve(), dict(pair.split("=", 1) for pair in environment)


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--shoal", type=build_argument, action="append", required=True)
    parser.add_argument("--cycles", type=int, default=2)
    parser.add_argument("--clients", type=int, default=64)
    parser.add_argument("--requests", type=int, default=4000)
    parser.add_argument("--rate", type=float, default=10)
    parser.add_argument("--light", type=float, default=20)
    parser.add_argument("--quiet", type=float, default=12)
    parser.add_argument("--spaces", type=int, default=8)
    parser.add_argument("--threads", type=int, default=400)
    parser.add_argument("--keep-log", action="store_true")
    options = parser.parse_args()
    (ROOT / "target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT / "target", prefix="retention-") as sandbox:
        run(options, Path(sandbox))


if __name__ == "__main__":
    main()
