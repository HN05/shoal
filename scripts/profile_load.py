#!/usr/bin/env python3
"""Measure Shoal's latency under load.

Builds the `profiling` cargo profile and starts a foreground daemon in a
temporary home and state directory, as profile_shoal.py does, so nothing
reaches the user's own daemon. It loads the machine and the daemon, times the
chosen commands and the agents' hook calls over --duration seconds, and
reports their p50, p95, p99 and max. It then reads the daemon's slow record
and sums where the slow units' time went per kind.

  python3 scripts/profile_load.py --cpu 8 --io 2 --memory 2G \\
      --agents 20 --subscribers 5 --duration 60

Machine load comes from processes the tool starts: --cpu busy loops, --io
writers that write and fsync in the sandbox, and --memory held. Shoal load
comes from --agents workspaces, each of whose simulated agent sends the hook
calls of a Claude Code agent's tool call --rate times a second, and
--subscribers live subscriptions to every record topic, as an app holds.
It stops the process group of the processes it starts as it ends. Beside the latencies, it reports each daemon's CPU time over the
measurement and how many changes each subscription received.

--compare REF builds REF in a worktree under target/ and runs a daemon of
each build side by side, each with the same Shoal load, under the same
machine load. It alternates the timed runs of the two builds and reports each
percentile of each, with the difference.

  python3 scripts/profile_load.py --compare main --cpu 8 --agents 20

--places workspaces each run an idle agent in a zmx session, with the helper
processes an open place keeps, and --queued agents wait behind a blocker.
With neither, nor --agents, it measures an idle daemon. On Linux it reports
the CPU time and memory of each build's processes by role, as
profile_processes.py does.

  python3 scripts/profile_load.py --compare main --places 10 --queued 20

--record DIR samples each daemon with samply, which must be on PATH.
"""
import argparse
import collections
import contextlib
import itertools
import json
import os
import re
import shlex
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

import fake_forge
import profile_processes
from profile_shoal import IDENTITY, fixture_repository
from sandbox import ROOT, build
from sandbox_hub import Machine, wait_until

DEFAULT_COMMANDS = ("list --json", "status --json")
# How often the daemon polls an item it watches.
POLL_SECONDS = 30
# An agent that opens its place and then only waits.
IDLE_AGENT = """\
[agents]
default = "claude"
[agents.profiles.claude]
command = ["sh", "-c", "exec sleep 1000000", "claude"]
"""
PLACE_SECONDS = 45
LINUX = sys.platform == "linux"
COMPARED = ROOT / "target" / "profile-load"
PERCENTILES = (50, 95, 99)
IO_CHUNK = 1 << 20
IO_FILE_CHUNKS = 64
SIZE = re.compile(r"^(\d+)([KMG]?)$")
UNITS = {"": 1, "K": 1 << 10, "M": 1 << 20, "G": 1 << 30}
# What the hooks of a Claude Code agent send for one Bash call: the edit
# report before it, then its turn state, edit report and delivery after.
HOOK_CALLS = (
    ("edit", ["internal", "edit", "--integration", "claude"], "PreToolUse"),
    ("agent-state", ["internal", "agent-state", "working"], "PostToolUse"),
    ("edit", ["internal", "edit", "--integration", "claude"], "PostToolUse"),
    ("deliver", ["internal", "deliver", "--integration", "claude"], "PostToolUse"),
)
CPU_LOOP = "while True: pass"
MEMORY_HOLD = ("import sys, time\n"
               "held = bytearray(int(sys.argv[1]))\n"
               "for page in range(0, len(held), 4096): held[page] = 1\n"
               "time.sleep(1e9)\n")
IO_WRITE = ("import os, sys\n"
            "chunk = os.urandom(int(sys.argv[2]))\n"
            "while True:\n"
            "    with open(sys.argv[1], 'wb') as out:\n"
            "        for _ in range(int(sys.argv[3])):\n"
            "            out.write(chunk); out.flush(); os.fsync(out.fileno())\n")


def size(text):
    """The bytes a size such as 512M or 2G names."""
    match = SIZE.match(text.upper())
    if not match:
        raise argparse.ArgumentTypeError(f"expected a size such as 512M or 2G, got {text}")
    return int(match.group(1)) * UNITS[match.group(2)]


def percentile(values, percent):
    """The nearest-rank `percent` percentile of `values`."""
    ordered = sorted(values)
    rank = max(1, -(-len(ordered) * percent // 100))
    return ordered[rank - 1]


def summary(values):
    return {**{f"p{percent}": percentile(values, percent) for percent in PERCENTILES},
            "max": max(values)}


class Group:
    """The process group of every process the run starts, which `stop` ends."""

    def __init__(self):
        self.pgid = None

    def popen(self, args, **kwargs):
        process = subprocess.Popen(args, process_group=self.pgid or 0, **kwargs)
        self.pgid = self.pgid or process.pid
        return process

    def stop(self):
        if self.pgid is None:
            return
        with contextlib.suppress(ProcessLookupError):
            os.killpg(self.pgid, signal.SIGTERM)


class Daemon:
    """A sandboxed daemon of the build `name`, shown as `label`, with its
    fixture and its Shoal load."""

    def __init__(self, name, label, sandbox, shoal, group):
        self.name, self.label = name, label
        self.protocol = protocol_version(label)
        self.machine = Machine(name, sandbox / name, shoal, IDENTITY)
        self.group = group
        self.workspaces = []
        self.process = None

    @contextlib.contextmanager
    def running(self):
        with open(self.machine.log_path, "w") as log:
            self.process = self.group.popen(
                [str(self.machine.shoal), "daemon", "run"], env=self.machine.env,
                stdin=subprocess.DEVNULL, stdout=log, stderr=log)
            try:
                self.machine.wait_for_daemon(self.process)
                yield self
            finally:
                self.machine.run(["daemon", "stop"])
                self.process.wait()

    def prepare(self, options):
        repo = fixture_repository(self.machine)
        if options.repository_config:
            shutil.copy(options.repository_config, repo / ".shoal.toml")
        self.machine.register(repo, "project")
        for number in range(options.agents):
            self.workspaces.append(self.machine.create_workspace("project", f"agent-{number}"))
        for workspace in self.workspaces:
            wait_until(f"workspace {workspace['number']} to be ready",
                       lambda: self.state(workspace["id"]) == "ready")
        self.open_places(options.places)
        self.queue_agents(options.queued)

    def open_places(self, count):
        """Start `count` idle agents, each in a place of its own."""
        for number in range(count):
            self.start("--branch", f"place-{number}", "--now")
        if count:
            try:
                wait_until(f"{count} open places", lambda: self.watchers() >= count,
                           PLACE_SECONDS)
            except SystemExit:
                print(self.machine.run(["queue", "--text"]).stdout, file=sys.stderr)
                raise

    def watchers(self):
        return sum(process["role"] == "internal place-watch"
                   for process in self.processes().values())

    def queue_agents(self, count):
        """Queue `count` agents behind a workspace that is never done."""
        if not count:
            return
        blocker = self.machine.create_workspace("project", "blocker")
        for number in range(count):
            self.start("--branch", f"queued-{number}", "--add-blocker", f"s{blocker['number']}")

    def start(self, *args):
        self.machine.run(["start", "project", *args], check=True)

    def processes(self):
        """The processes of this daemon's state directory, as
        profile_processes.py samples them."""
        return profile_processes.sample(Path(self.machine.env["SHOAL_STATE_DIR"]))

    def sampled(self, directory, seconds):
        """samply sampling the daemon for `seconds` into `directory`."""
        output = Path(directory) / f"{self.name}.json"
        return self.group.popen(
            ["samply", "record", "--save-only", "--unstable-presymbolicate",
             "--duration", str(seconds), "-o", str(output), "--pid", str(self.process.pid)],
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)

    def state(self, space):
        return (self.machine.listed(space) or {}).get("state")

    def agent_env(self, workspace):
        exported = self.machine.json(["internal", "env", str(workspace["number"])])
        return {**self.machine.env, **exported}

    def timed(self, args, until, env=None, stdin=None, cwd=None):
        """Milliseconds a `shoal args` run took, and whether it succeeded. A
        run still going at `until`, the monotonic deadline of the
        measurement, is killed and fails."""
        began = time.perf_counter()
        try:
            result = subprocess.run([str(self.machine.shoal), *args],
                                    env=env or self.machine.env, cwd=cwd or self.machine.home,
                                    input=stdin, capture_output=True, text=True,
                                    timeout=max(0.0, until - time.monotonic()))
            succeeded = result.returncode == 0
        except subprocess.TimeoutExpired:
            succeeded = False
        return (time.perf_counter() - began) * 1000, succeeded

    @property
    def socket(self):
        return Path(self.machine.env["SHOAL_STATE_DIR"]) / "daemon.sock"

    def cpu_seconds(self):
        """The CPU time the daemon process has spent so far, as `ps` reports
        it, which macOS and Linux both have."""
        result = subprocess.run(["ps", "-o", "time=", "-p", str(self.process.pid)],
                                check=True, capture_output=True, text=True)
        return cpu_time(result.stdout.strip())

    def slow_record(self):
        result = self.machine.run(["--json", "daemon", "slow"])
        return json.loads(result.stdout) if result.returncode == 0 else None


class Timings:
    """Each measured call's milliseconds by (build, call), and how many failed."""

    def __init__(self):
        self.lock = threading.Lock()
        self.calls = collections.defaultdict(list)
        self.failed = collections.Counter()

    def add(self, daemon, call, millis, succeeded):
        with self.lock:
            self.calls[(daemon.name, call)].append(millis)
            if not succeeded:
                self.failed[(daemon.name, call)] += 1

    def names(self):
        return sorted({call for _, call in self.calls})


def machine_load(options, group, sandbox):
    python = sys.executable
    for _ in range(options.cpu):
        group.popen([python, "-c", CPU_LOOP], stdin=subprocess.DEVNULL)
    for number in range(options.io):
        target = sandbox / f"io-{number}"
        group.popen([python, "-c", IO_WRITE, str(target), str(IO_CHUNK), str(IO_FILE_CHUNKS)],
                    stdin=subprocess.DEVNULL)
    if options.memory:
        group.popen([python, "-c", MEMORY_HOLD, str(options.memory)], stdin=subprocess.DEVNULL)


TOPICS = ["repositories", "spaces", "links", "sessions", "threads", "approvals", "alerts"]


def subscribe(daemon, until, counts, failures):
    """Hold a subscription to every record topic until `until`, counting the
    changes it receives after its snapshot. It speaks the protocol's
    MessagePack frames itself, so it needs no client build. A refusal, a
    missing snapshot or an early close goes into `failures`, since the load
    would otherwise lack the subscription."""
    try:
        follow(daemon, until, counts)
    except Exception as error:
        failures.append(f"{daemon.label}: {error}")


def follow(daemon, until, counts):
    request = {"protocol": daemon.protocol, "id": 1,
               "method": {"subscribe": {"topics": TOPICS}}, "scope": None}
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
        connection.connect(str(daemon.socket))
        payload = pack(request)
        connection.sendall(len(payload).to_bytes(4, "big") + payload)
        snapshot = False
        while (left := until - time.monotonic()) > 0:
            connection.settimeout(left)
            try:
                response = unpack(read_frame(connection))
            except (TimeoutError, socket.timeout):
                break
            kind = response.get("type")
            if kind == "error":
                raise RuntimeError(f"the daemon refused the subscription: {response.get('data')}")
            snapshot = snapshot or kind == "records"
            if kind in ("record_changed", "record_removed"):
                counts[daemon.name] += 1
        if not snapshot:
            raise RuntimeError("the subscription received no snapshot")


def read_frame(connection):
    """The payload of the next frame: its length in 4 bytes, then itself."""
    length = int.from_bytes(read_exactly(connection, 4), "big")
    return read_exactly(connection, length)


def read_exactly(connection, count):
    data = b""
    while len(data) < count:
        chunk = connection.recv(count - len(data))
        if not chunk:
            raise ConnectionError("the daemon closed the subscription")
        data += chunk
    return data


def pack(value):
    """`value`, of maps, lists, strings, whole numbers, booleans and None, as
    MessagePack."""
    if value is None:
        return b"\xc0"
    if isinstance(value, bool):
        return b"\xc3" if value else b"\xc2"
    if isinstance(value, int):
        return b"\xcf" + value.to_bytes(8, "big") if value >= 0 else b"\xd3" + value.to_bytes(8, "big", signed=True)
    if isinstance(value, str):
        encoded = value.encode()
        return b"\xdb" + len(encoded).to_bytes(4, "big") + encoded
    if isinstance(value, list):
        return b"\xdd" + len(value).to_bytes(4, "big") + b"".join(map(pack, value))
    if isinstance(value, dict):
        items = b"".join(pack(key) + pack(item) for key, item in value.items())
        return b"\xdf" + len(value).to_bytes(4, "big") + items
    raise TypeError(f"cannot pack {type(value).__name__}")


def unpack(data):
    value, _ = unpack_at(data, 0)
    return value


def unpack_at(data, at):
    """The MessagePack value at `at` of `data`, and where the next begins."""
    first = data[at]
    at += 1
    if first <= 0x7f:
        return first, at
    if first >= 0xe0:
        return first - 0x100, at
    if 0x80 <= first <= 0x8f:
        return unpack_map(data, at, first & 0x0f)
    if 0x90 <= first <= 0x9f:
        return unpack_list(data, at, first & 0x0f)
    if 0xa0 <= first <= 0xbf:
        size = first & 0x1f
        return data[at:at + size].decode(), at + size
    fixed = {0xc0: (None, 0), 0xc2: (False, 0), 0xc3: (True, 0)}
    if first in fixed:
        return fixed[first][0], at
    sized = {0xcc: 1, 0xcd: 2, 0xce: 4, 0xcf: 8}
    if first in sized:
        size = sized[first]
        return int.from_bytes(data[at:at + size], "big"), at + size
    signed = {0xd0: 1, 0xd1: 2, 0xd2: 4, 0xd3: 8}
    if first in signed:
        size = signed[first]
        return int.from_bytes(data[at:at + size], "big", signed=True), at + size
    if first in (0xca, 0xcb):
        size = 4 if first == 0xca else 8
        return struct.unpack(">f" if size == 4 else ">d", data[at:at + size])[0], at + size
    lengths = {0xd9: 1, 0xda: 2, 0xdb: 4, 0xc4: 1, 0xc5: 2, 0xc6: 4}
    if first in lengths:
        width = lengths[first]
        size = int.from_bytes(data[at:at + width], "big")
        at += width
        chunk = data[at:at + size]
        return (chunk.decode() if first in (0xd9, 0xda, 0xdb) else chunk), at + size
    counts = {0xdc: (2, unpack_list), 0xdd: (4, unpack_list),
              0xde: (2, unpack_map), 0xdf: (4, unpack_map)}
    if first in counts:
        width, read = counts[first]
        return read(data, at + width, int.from_bytes(data[at:at + width], "big"))
    raise ValueError(f"unsupported MessagePack byte {first:#x}")


def unpack_list(data, at, count):
    items = []
    for _ in range(count):
        item, at = unpack_at(data, at)
        items.append(item)
    return items, at


def unpack_map(data, at, count):
    entries = {}
    for _ in range(count):
        key, at = unpack_at(data, at)
        value, at = unpack_at(data, at)
        entries[key if not isinstance(key, list) else tuple(key)] = value
    return entries, at


def subscribers(daemon, count, until, counts, failures):
    return [threading.Thread(target=subscribe, daemon=True,
                             args=(daemon, until, counts, failures))
            for _ in range(count)]


def hook_event(name, workspace, call):
    return json.dumps({"hook_event_name": name, "tool_name": "Bash",
                       "tool_use_id": call, "tool_input": {"command": "true"},
                       "session_id": "profile-load", "cwd": workspace["path"]})


def simulate_agent(daemon, workspace, rate, until, timings):
    """Send the hook calls of one tool call `rate` times a second until `until`."""
    env = daemon.agent_env(workspace)
    period, calls = 1 / rate, 0
    while (now := time.monotonic()) < until:
        calls += 1
        for name, args, event in HOOK_CALLS:
            if time.monotonic() >= until:
                return
            stdin = hook_event(event, workspace, f"call-{calls}")
            millis, succeeded = daemon.timed(args, until, env=env, stdin=stdin,
                                             cwd=workspace["path"])
            timings.add(daemon, f"hook {name}", millis, succeeded)
        time.sleep(pause(period, now, time.monotonic(), until))


def pause(period, began, now, until):
    """Seconds to wait at `now` before the call that follows one begun at
    `began`, `period` apart, but never past `until`."""
    return max(0.0, min(began + period, until) - now)


def measure_commands(daemons, commands, until, timings):
    while time.monotonic() < until:
        for command in commands:
            for daemon in daemons:
                if time.monotonic() >= until:
                    return
                millis, succeeded = daemon.timed(shlex.split(command), until)
                timings.add(daemon, command, millis, succeeded)


def forge_read(forge, number):
    return ["forge", "api", f"repos/{{owner}}/{{repo}}/issues?page={number}",
            "--repo", f"https://{forge.host}/demo/project"]


def poll_forge(daemon, forge, lists, until, timings):
    """Read each of `lists` lists of `forge` every POLL_SECONDS, spread
    evenly, as the daemon polls the items it watches."""
    began = time.monotonic()
    for read in itertools.count():
        due = began + read * POLL_SECONDS / lists
        if due >= until:
            return
        time.sleep(max(0.0, due - time.monotonic()))
        millis, succeeded = daemon.timed(forge_read(forge, read % lists), until)
        timings.add(daemon, "forge api", millis, succeeded)


def load_daemon(daemon, options, forge, until, timings, counts, failures):
    threads = subscribers(daemon, options.subscribers, until, counts, failures)
    threads += [threading.Thread(target=simulate_agent, daemon=True,
                                 args=(daemon, workspace, options.rate, until, timings))
                for workspace in daemon.workspaces]
    if forge:
        threads.append(threading.Thread(
            target=poll_forge, daemon=True,
            args=(daemon, forge, options.forge_lists, until, timings)))
    for thread in threads:
        thread.start()
    return threads


def where_time_went(record):
    """The milliseconds the slow units of `record` spent per kind, and their count."""
    kinds = collections.Counter()
    for unit in record:
        for time_of_kind in unit["kinds"]:
            kinds[time_of_kind["kind"]] += time_of_kind["ms"]
    return kinds, len(record)


COLUMNS = [f"p{percent}" for percent in PERCENTILES] + ["max"]


def report(timings, build):
    print(f"{'call':<32} {'runs':>6} {'failed':>6}" + "".join(f"{column:>9}" for column in COLUMNS))
    for call in timings.names():
        values = timings.calls.get((build, call))
        if not values:
            continue
        row = summary(values)
        print(f"{call:<32} {len(values):>6} {timings.failed[(build, call)]:>6}"
              + "".join(f"{row[column]:>9.1f}" for column in COLUMNS))


def report_compared(timings, base, head):
    """Each percentile of each call of the builds `base` and `head`, with
    the difference, after how many of each build's calls failed, which a
    fast failure would otherwise hide. A build the measurement ended
    before it ran a call shows `-` for it."""
    print(f"{'call':<32} {'':<6} {base.label:>10} {head.label:>10} {'diff':>9}")
    for call in timings.names():
        measured = [timings.calls.get((build.name, call)) for build in (base, head)]
        builds = list(zip((base, head), measured))
        failed = [timings.failed[(build.name, call)] if values else None
                  for build, values in builds]
        print(row(call, "failed", failed, "d"))
        summaries = [summary(values) if values else None for values in measured]
        for column in COLUMNS:
            print(row("", column, [found and found[column] for found in summaries], ".1f"))


def row(call, stat, values, spec):
    """A comparison row of `call`'s `stat` for each build, `-` for a build
    with no value, and the difference when both have one."""
    shown = [f"{value:>10{spec}}" if value is not None else f"{'-':>10}" for value in values]
    before, after = values
    diff = f"{after - before:>+9{spec}}" if None not in values else f"{'-':>9}"
    return f"{call:<32} {stat:<6} {shown[0]} {shown[1]} {diff}"


def report_work(daemons, cpu, counts, options):
    """Each daemon's CPU seconds over the measurement, and the changes each
    of its subscriptions received on average."""
    print(f"\n{'daemon':<12} {'cpu s':>9} {'changes per subscription':>26}")
    for daemon in daemons:
        received = counts[daemon.name] / options.subscribers if options.subscribers else 0
        print(f"{daemon.label:<12} {cpu[daemon.name]:>9.2f} {received:>26.1f}")


def report_processes(daemons, costs):
    """What each role of each daemon's processes cost, and with two builds
    how they differ."""
    if len(daemons) == 2:
        base, head = daemons
        print(f"\nprocesses, {base.label} → {head.label}")
        print("\n".join(profile_processes.compared(costs[base.name], costs[head.name])))
    else:
        print(f"\nprocesses of {daemons[0].label}")
        print("\n".join(profile_processes.report(costs[daemons[0].name])))


def report_slow(daemon, record):
    if record is None:
        print(f"\n{daemon.label} keeps no slow record")
        return
    kinds, count = where_time_went(record)
    print(f"\nslow units of {daemon.label}: {count}")
    for kind, millis in kinds.most_common():
        print(f"  {kind:<12} {millis:>10.1f} ms")


def run(options, sandbox, group, builds, daemons):
    """Load the machine and the daemon of each of `builds`, (name, label,
    shoal) triples, which go into `daemons`, then measure and report."""
    with contextlib.ExitStack() as running:
        forge = None
        if options.forge_lists:
            forge, authority = running.enter_context(fake_forge.serving(sandbox / "forge"))
        for name, label, shoal in builds:
            daemon = Daemon(name, label, sandbox, shoal, group)
            config = IDLE_AGENT
            if forge:
                config += f'[machine.forges."{forge.host}"]\ntype = "forgejo"\n'
                daemon.machine.env["SSL_CERT_FILE"] = str(authority)
            daemon.machine.configure(config)
            daemons.append(daemon)
            running.enter_context(daemon.running())
            daemon.prepare(options)
            for number in range(options.forge_lists):
                daemon.machine.run(forge_read(forge, number), check=True)
        machine_load(options, group, sandbox)
        until = time.monotonic() + options.duration
        timings, counts, failures = Timings(), collections.Counter(), []
        began = time.monotonic()
        cpu = {daemon.name: daemon.cpu_seconds() for daemon in daemons}
        processes = {daemon.name: daemon.processes() for daemon in daemons} if LINUX else {}
        samplers = [daemon.sampled(options.record, options.duration)
                    for daemon in daemons if options.record]
        threads = [thread for daemon in daemons
                   for thread in load_daemon(daemon, options, forge, until, timings, counts, failures)]
        if options.no_commands:
            time.sleep(max(0.0, until - time.monotonic()))
        else:
            measure_commands(daemons, options.command or DEFAULT_COMMANDS, until, timings)
        for thread in threads:
            thread.join()
        if failures:
            sys.exit("subscriptions failed, so the load lacked them:\n" + "\n".join(failures))
        cpu = {daemon.name: daemon.cpu_seconds() - cpu[daemon.name] for daemon in daemons}
        costs = {daemon.name: profile_processes.usage(
            processes[daemon.name], daemon.processes(), time.monotonic() - began)
            for daemon in daemons if LINUX}
        for sampler in samplers:
            sampler.wait()
        records = [(daemon, daemon.slow_record()) for daemon in daemons]
    if len(daemons) == 2:
        report_compared(timings, *daemons)
    else:
        report(timings, daemons[0].name)
    report_work(daemons, cpu, counts, options)
    if costs:
        report_processes(daemons, costs)
    for daemon, record in records:
        report_slow(daemon, record)


def git(*args, cwd=ROOT):
    """What Git prints for `args` in the repository, without the caller's Git
    variables, which would point it elsewhere."""
    env = {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}
    return subprocess.run(["git", *args], cwd=cwd, env=env, check=True,
                          capture_output=True, text=True).stdout.strip()


def cpu_time(text):
    """Seconds of `ps`'s CPU time, as `[[days-]hours:]minutes:seconds`."""
    days, _, clock = text.rpartition("-")
    seconds = 0.0
    for part in clock.split(":"):
        seconds = seconds * 60 + float(part)
    return seconds + int(days or 0) * 86400


def protocol_version(ref):
    """The protocol version of the build of `ref`, HEAD's from the working
    tree, which the build of HEAD compiles."""
    path = "crates/shoal-protocol/src/protocol/version.rs"
    source = (ROOT / path).read_text() if ref == "HEAD" else git("show", f"{ref}:{path}")
    return int(re.search(r"pub const VERSION: u32 = (\d+);", source).group(1))


def build_ref(ref):
    """A `profiling` build of `ref`, made in a worktree under target/ with a
    target directory of its own, which later comparisons reuse."""
    commit = git("rev-parse", "--verify", f"{ref}^{{commit}}")
    built = COMPARED / f"shoal-{commit[:12]}"
    if built.exists():
        return built
    worktree = COMPARED / f"worktree-{commit[:12]}"
    COMPARED.mkdir(parents=True, exist_ok=True)
    git("worktree", "add", "--detach", str(worktree), commit)
    try:
        output = subprocess.run(
            ["cargo", "build", "--profile", "profiling", "--bin", "shoal",
             "--message-format=json-render-diagnostics"],
            cwd=worktree, env={**os.environ, "CARGO_TARGET_DIR": str(COMPARED / "target")},
            check=True, stdout=subprocess.PIPE, text=True).stdout
        shutil.copy2(executable(output), built)
    finally:
        git("worktree", "remove", "--force", str(worktree))
    return built


def executable(output):
    for line in output.splitlines():
        message = json.loads(line)
        if message.get("reason") == "compiler-artifact" and message.get("executable"):
            return Path(message["executable"])
    sys.exit("cargo built no shoal executable")


def absolute(text):
    """The path `text` names here, since commands run elsewhere."""
    return Path(text).absolute()


def parser():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--duration", type=float, default=30,
                        help="seconds to measure under load (default 30)")
    parser.add_argument("--command", action="append", metavar="ARGS",
                        help="shoal arguments to time; repeatable "
                             f"(default: {', '.join(DEFAULT_COMMANDS)})")
    parser.add_argument("--no-commands", action="store_true",
                        help="time no commands, to measure what the daemon does on its own")
    parser.add_argument("--cpu", type=int, default=0, metavar="N", help="busy processes")
    parser.add_argument("--io", type=int, default=0, metavar="N",
                        help="processes that write and fsync in the sandbox")
    parser.add_argument("--memory", type=size, default=0, metavar="SIZE",
                        help="memory to hold, such as 2G")
    parser.add_argument("--agents", type=int, default=0, metavar="N",
                        help="workspaces whose simulated agent sends hook calls")
    parser.add_argument("--rate", type=float, default=1.0, metavar="HZ",
                        help="tool calls a second each agent's hooks report (default 1)")
    parser.add_argument("--subscribers", type=int, default=0, metavar="N",
                        help="live subscriptions to every record topic, as an app holds")
    parser.add_argument("--places", type=int, default=0, metavar="N",
                        help="workspaces whose idle agent runs in a zmx session (Linux only)")
    parser.add_argument("--queued", type=int, default=0, metavar="N",
                        help="agents that wait in the queue behind a blocker")
    parser.add_argument("--forge-lists", type=int, default=0, metavar="N",
                        help="lists each daemon polls on a fake forge")
    parser.add_argument("--repository-config", type=Path, metavar="FILE",
                        help="use FILE as the fixture repository's .shoal.toml")
    parser.add_argument("--compare", metavar="REF",
                        help="also build REF and compare its figures with this tree's")
    parser.add_argument("--shoal", type=absolute, metavar="FILE",
                        help="measure this built `shoal` instead of building this tree")
    parser.add_argument("--compare-shoal", type=absolute, metavar="FILE",
                        help="with --compare, this built `shoal` of REF instead of building it")
    parser.add_argument("--record", type=Path, metavar="DIR",
                        help="sample each daemon with samply into DIR")
    parser.add_argument("--keep", action="store_true",
                        help="keep the temporary homes, states and daemon logs")
    return parser


def main():
    arguments = parser()
    options = arguments.parse_args()
    if options.duration <= 0 or options.rate <= 0:
        arguments.error("--duration and --rate must be positive")
    if options.places and not LINUX:
        arguments.error("--places needs Linux")
    if options.compare_shoal and not options.compare:
        arguments.error("--compare-shoal needs --compare")
    for built in filter(None, (options.shoal, options.compare_shoal)):
        if built.name != "shoal":
            arguments.error(f"{built} must be named shoal, as the process report expects")
    if options.record:
        options.record.mkdir(parents=True, exist_ok=True)
    builds = [("head", "HEAD", options.shoal or build("profiling"))]
    if options.compare:
        builds.insert(0, ("base", options.compare,
                          options.compare_shoal or build_ref(options.compare)))
    sandbox = Path(tempfile.mkdtemp(prefix="shoal-load-")).resolve()
    group, daemons = Group(), []
    # A terminated run stops its daemons and removes its sandboxes too.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(128 + signal.SIGTERM))
    try:
        run(options, sandbox, group, builds, daemons)
    finally:
        group.stop()
        if options.keep:
            for daemon in daemons:
                print(f"kept {daemon.machine.kept()}")
        else:
            for daemon in daemons:
                daemon.machine.remove()
            shutil.rmtree(sandbox, ignore_errors=True)


if __name__ == "__main__":
    main()
