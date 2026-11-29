#!/usr/bin/env python3
"""Profile a Shoal command against a daemon in a temporary home.

Builds the `profiling` cargo profile, starts a foreground daemon with
SHOAL_PROFILE=1 in a fresh home and state directory, runs each --setup command
once and the command once untimed, then times the command --runs times and
sums the timing lines the CLI and daemon print. `{repo}` in any argument names
a one-commit Git repository created for the run. --sample records the daemon
and the untimed run with samply, for `samply load`.

  python3 scripts/profile_shoal.py --setup 'repo add {repo} --name project' \\
      --setup 'add project fix-1' -- work

--across-machines starts three daemons instead, each in a home and state
directory of its own: a hub, and the machines `caller` and `owner`, which join
it. The owner registers `{repo}` and creates a workspace, which `{space}`
names by its number; --setup runs there. The command runs on the caller,
which forwards what it does for the space through the hub. The report lists
each machine's timing lines apart: its daemon's requests, each link call it
makes (`link`) and each it answers (`answer`).

  python3 scripts/profile_shoal.py --across-machines -- log {space}
"""
import argparse
import collections
import contextlib
import re
import shlex
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from sandbox import build
from sandbox_hub import HUB_CONFIG, Machine, visible_across

LINE = re.compile(r"^profile (\w+) ([\d.]+)ms (.*)$")
IDENTITY = {f"GIT_{role}_{field}": value for role in ("AUTHOR", "COMMITTER")
            for field, value in (("NAME", "Shoal Profile"), ("EMAIL", "profile@example.invalid"))}
DAEMON_LINES_SECONDS = 10
TOP_ROWS = 25


def timing(line):
    """The kind, milliseconds and subject of a timing line, none for any other."""
    match = LINE.match(line)
    return match and (match.group(1), float(match.group(2)), match.group(3))


def summarize(lines, runs):
    """Rows of (machine, kind, subject, count, per-run ms, max ms), costliest
    first, of the (machine, line) pairs `lines`."""
    totals = {}
    for machine, line in lines:
        if parsed := timing(line):
            kind, millis, subject = parsed
            count, total, longest = totals.get((machine, kind, subject), (0, 0.0, 0.0))
            totals[(machine, kind, subject)] = (count + 1, total + millis, max(longest, millis))
    rows = [(machine, kind, subject, count, total / runs, longest)
            for (machine, kind, subject), (count, total, longest) in totals.items()]
    return sorted(rows, key=lambda row: row[4], reverse=True)


def report(walls, rows, machines, sandbox):
    print(f"wall ms over {len(walls)} runs: min {min(walls):.1f}, "
          f"median {statistics.median(walls):.1f}, max {max(walls):.1f}")
    for machine in machines:
        own = [row for row in rows if row[0] == machine.name]
        if not own:
            continue
        if len(machines) > 1:
            print(f"\n{machine.name}:")
        print(f"\n{'kind':<8} {'count':>6} {'ms/run':>9} {'max ms':>8}  subject")
        for _, kind, subject, count, per_run, longest in own[:TOP_ROWS]:
            subject = subject.replace(str(sandbox), "$SANDBOX")
            print(f"{kind:<8} {count:>6} {per_run:>9.1f} {longest:>8.1f}  {subject}")


def settled(lines, caller, cli_lines):
    """Whether the (machine, line) pairs `lines` hold every daemon's timing of
    what the CLI's `cli_lines` led to, which each prints after it replies: a
    request on the `caller` for each call, and an answer on another machine
    for each link call that forwards a request."""
    calls = sum(1 for line in cli_lines if line.startswith("profile call "))
    requests, forwarded, answers = 0, collections.Counter(), collections.Counter()
    for machine, line in lines:
        kind, _, subject = timing(line) or (None, None, None)
        if kind == "request" and machine == caller:
            requests += 1
        elif kind == "link":
            # A call that forwards a request names it after its own name,
            # and the span it is part of after " within ".
            call = subject.split(" within ")[0]
            if " " in call:
                forwarded[call] += 1
        elif kind == "answer":
            answers[subject] += 1
    return requests >= calls and all(answers[subject] >= count
                                     for subject, count in forwarded.items())


def fixture_repository(machine):
    repo = machine.path / "repo"
    repo.mkdir()
    (repo / "README.md").write_text("Profiling fixture\n")
    for args in (["init", "-q", "-b", "main"], ["add", "README.md"],
                 ["commit", "-qm", "Add README"]):
        subprocess.run(["git", "-C", str(repo), *args], env=machine.env, check=True)
    return repo


def filled(args, values):
    """`args` with each `{name}` replaced by `values[name]`."""
    for name, value in values.items():
        args = [part.replace(f"{{{name}}}", str(value)) for part in args]
    return args


def sampler(output):
    """The command that records what it runs with samply to `output`."""
    return ("samply", "record", "--save-only", "-o", str(output), "--")


def measure(machine, command, runs):
    """Wall milliseconds of each run and the timing lines the CLI printed."""
    walls, lines = [], []
    for _ in range(runs):
        began = time.perf_counter()
        result = machine.run(command)
        walls.append((time.perf_counter() - began) * 1000)
        lines += result.stderr.splitlines()
    if result.returncode != 0:
        print(f"shoal {' '.join(command)} exited {result.returncode}:\n"
              f"{result.stderr}", file=sys.stderr)
    return walls, lines


def daemon_lines(machines, offsets, caller, cli_lines):
    """Each daemon's log from its offset, as (machine, line) pairs, once they
    are `settled`, or after a generous limit."""
    deadline = time.monotonic() + DAEMON_LINES_SECONDS
    while True:
        lines = []
        for machine in machines:
            with open(machine.log_path) as log:
                log.seek(offsets[machine.name])
                lines += [(machine.name, line) for line in log.read().splitlines()]
        if settled(lines, caller.name, cli_lines) or time.monotonic() >= deadline:
            return lines
        time.sleep(0.05)


def profiled_machine(name, sandbox, shoal):
    """The machine `name` in a sandbox of its own below `sandbox`, with
    Shoal's timing lines on."""
    machine = Machine(name, sandbox / name, shoal, IDENTITY)
    machine.env["SHOAL_PROFILE"] = "1"
    return machine


def machines_for(options, sandbox, shoal):
    """The machines of the run, in the order the report lists them: for
    --across-machines the caller, the hub and the owner."""
    if not options.across_machines:
        return [profiled_machine("local", sandbox, shoal)]
    caller, hub, owner = (profiled_machine(name, sandbox, shoal)
                          for name in ("caller", "hub", "owner"))
    hub.configure(HUB_CONFIG)
    return [caller, hub, owner]


def prepare(options, machines):
    """The machine the command runs on, once each setup ran, and the values of
    its placeholders."""
    if not options.across_machines:
        [local] = machines
        values = {"repo": fixture_repository(local)}
        run_setups(local, options.setup, values)
        return local, values
    caller, hub, owner = machines
    caller.join(hub)
    owner.join(hub)
    repo = fixture_repository(owner)
    space = owner.create_workspace(owner.register(repo, "project"), "profiled")
    values = {"repo": repo, "space": visible_across(owner, caller, space)}
    run_setups(owner, options.setup, values)
    return caller, values


def run_setups(machine, setups, values):
    for setup in setups:
        machine.run(filled(shlex.split(setup), values), check=True)


def profile(options, machines, sandbox):
    recording = recorder(options, sandbox)
    with contextlib.ExitStack() as running:
        for machine in machines:
            running.enter_context(machine.running(recording(f"{machine.name}-daemon")))
        caller, values = prepare(options, machines)
        command = filled(options.command, values)
        # One untimed run warms caches, and is the one samply records.
        caller.run(command, prefix=recording("cli"))
        offsets = log_offsets(machines)
        walls, cli_lines = measure(caller, command, options.runs)
        lines = [(caller.name, line) for line in cli_lines]
        lines += daemon_lines(machines, offsets, caller, cli_lines)
    report(walls, summarize(lines, options.runs), machines, sandbox)


def recorder(options, sandbox):
    """The command prefix that records a run named `name` with samply into
    `sandbox` under --sample, none without it."""
    if not options.sample:
        return lambda name: ()
    return lambda name: sampler(sandbox / f"{name}.json.gz")


def log_offsets(machines):
    """Where each machine's daemon log ends now, by machine name."""
    return {machine.name: machine.log_path.stat().st_size for machine in machines}


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--runs", type=int, default=5, help="timed runs (default 5)")
    parser.add_argument("--setup", action="append", default=[], metavar="ARGS",
                        help="shoal arguments to run once before timing; repeatable")
    parser.add_argument("--across-machines", action="store_true",
                        help="run the command on a machine joined to a hub, for a space "
                             "{space} on another joined machine")
    parser.add_argument("--sample", action="store_true",
                        help="record each daemon and one command run with samply")
    parser.add_argument("--keep", action="store_true",
                        help="keep the temporary homes, states and daemon logs")
    parser.add_argument("command", nargs="+", help="shoal arguments to time")
    options = parser.parse_args()
    if options.runs < 1:
        parser.error("--runs must be at least 1")
    if options.sample and not shutil.which("samply"):
        parser.error("--sample needs samply: cargo install --locked samply")
    shoal = build("profiling")
    sandbox = Path(tempfile.mkdtemp(prefix="shoal-profile-")).resolve()
    machines = []
    try:
        machines = machines_for(options, sandbox, shoal)
        profile(options, machines, sandbox)
    finally:
        if options.keep or options.sample:
            keep(machines, sandbox, options)
        else:
            discard(machines, sandbox)


def keep(machines, sandbox, options):
    for machine in machines:
        print(f"\nkept {machine.kept()}")
    if options.sample:
        for recording in sorted(sandbox.glob("*.json.gz")):
            print(f"samply load {recording}")


def discard(machines, sandbox):
    for machine in machines:
        machine.remove()
    shutil.rmtree(sandbox, ignore_errors=True)


if __name__ == "__main__":
    main()
