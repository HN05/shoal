#!/usr/bin/env python3
"""Show what Shoal's own processes cost: CPU time and memory, by role.

Samples every running Shoal process twice, --duration seconds apart, stops
nothing and reads nothing but /proc, so it is safe on a daemon in use. It
groups the processes by role, such as the daemon or `internal place-watch`,
and lists the daemon's threads. It needs Linux.

  python3 scripts/profile_processes.py
  python3 scripts/profile_processes.py --save before.json
  python3 scripts/profile_processes.py --against before.json

docs/profiling.md says what the figures count and leave out."""
import argparse
import collections
import contextlib
import json
import os
import sys
import time
from pathlib import Path

PROC = Path("/proc")
TICKS = os.sysconf("SC_CLK_TCK")
FLAGS_WITH_VALUES = ("--state-dir",)
DAEMON = "daemon"


def words(argv):
    """The words of a Shoal command line without its global flags."""
    found, rest = [], iter(argv[1:])
    for word in rest:
        if word in FLAGS_WITH_VALUES:
            next(rest, None)
        elif not word.startswith("-"):
            found.append(word)
    return found


def role(argv):
    """What the Shoal process of `argv` does, or None for another program's.
    It names a command, never its arguments, which can hold a task's text."""
    if not argv or os.path.basename(argv[0]) != "shoal":
        return None
    named = words(argv)
    if named[:2] == ["daemon", "run"]:
        return DAEMON
    return " ".join(named[:2] if named[:1] == ["internal"] else named[:1]) or "shoal"


def state_dir(argv):
    """The state directory `argv` names, or None."""
    for at, word in enumerate(argv):
        if word == "--state-dir" and at + 1 < len(argv):
            return argv[at + 1]
        if word.startswith("--state-dir="):
            return word.partition("=")[2]
    return None


def stat_fields(text):
    """The name in a /proc stat line, its CPU seconds and its start time. The
    name can itself hold spaces and parentheses."""
    name = text[text.index("(") + 1:text.rindex(")")]
    rest = text[text.rindex(")") + 2:].split()
    return name, (int(rest[11]) + int(rest[12])) / TICKS, int(rest[19])


def private_kib(status):
    """The anonymous memory a /proc status counts, resident or swapped out."""
    sizes = dict(line.split(":", 1) for line in status.splitlines() if ":" in line)
    return sum(int(sizes[key].split()[0]) for key in ("RssAnon", "VmSwap") if key in sizes)


def lock_pid(directory):
    """The process ID the lock of the daemon at `directory` names, or None."""
    try:
        return json.loads((Path(directory) / "daemon.lock").read_text())["pid"]
    except (OSError, ValueError, KeyError):
        return None


def read_threads(tasks):
    """The stat fields of each thread in `tasks` but those that end while
    they are read, as the daemon's blocking threads do."""
    found = []
    for thread in tasks.iterdir():
        with contextlib.suppress(FileNotFoundError, ProcessLookupError):
            found.append(stat_fields((thread / "stat").read_text()))
    return found


def read_process(directory):
    """The Shoal process at `directory` of /proc, or None for another
    program, another user's process, or one that ended."""
    try:
        if directory.stat().st_uid != os.getuid():
            return None
        argv = (directory / "cmdline").read_bytes().decode(errors="replace").split("\0")[:-1]
        named = role(argv)
        if named is None:
            return None
        _, cpu, started = stat_fields((directory / "stat").read_text())
        threads = read_threads(directory / "task")
        by_name = collections.Counter()
        for name, seconds, _ in threads:
            by_name[name] += seconds
        return {"key": f"{directory.name}:{started}", "pid": int(directory.name), "role": named,
                "state_dir": state_dir(argv), "cpu": cpu, "threads": len(threads),
                "kib": private_kib((directory / "status").read_text()),
                "thread_cpu": dict(by_name)}
    except (OSError, ValueError):
        return None


def sample(directory=None):
    """Every Shoal process of the user by its key, or those of the state
    directory `directory`: its daemon, and the processes that name it."""
    daemon = lock_pid(directory) if directory else None
    found = (read_process(entry) for entry in PROC.iterdir() if entry.name.isdigit())
    return {process["key"]: process for process in found
            if process and (directory is None or process["pid"] == daemon
                            or process["state_dir"] == str(directory))}


def usage(before, after, seconds):
    """What each role cost between two samples `seconds` apart. A process
    that started meanwhile counts all its CPU time; one that ended counts
    none, since /proc forgets it."""
    roles = {}
    for key, process in after.items():
        earlier = before.get(key, {"cpu": 0.0, "thread_cpu": {}})
        row = roles.setdefault(process["role"], {"count": 0, "cpu": 0.0, "kib": 0,
                                                 "threads": 0, "thread_cpu": {}})
        row["count"] += 1
        row["cpu"] += (process["cpu"] - earlier["cpu"]) * 1000 / seconds
        row["kib"] += process["kib"]
        row["threads"] += process["threads"]
        for name, cpu in process["thread_cpu"].items():
            spent = max(0.0, cpu - earlier["thread_cpu"].get(name, 0.0)) * 1000 / seconds
            row["thread_cpu"][name] = row["thread_cpu"].get(name, 0.0) + spent
    return roles


def total(roles):
    return {field: sum(row[field] for row in roles.values())
            for field in ("count", "cpu", "kib", "threads")}


def cells(row):
    return f"{row['count']:>6} {row['cpu']:>10.1f} {row['kib'] / 1024:>9.1f} {row['threads']:>8}"


def report(roles):
    lines = [f"{'role':<28} {'count':>6} {'cpu ms/s':>10} {'MiB':>9} {'threads':>8}"]
    for name, row in sorted(roles.items(), key=lambda role: -role[1]["cpu"]):
        lines.append(f"{name:<28} {cells(row)}")
    lines.append(f"{'all':<28} {cells(total(roles))}")
    if DAEMON in roles:
        lines += ["", "daemon threads, cpu ms/s:"]
        threads = roles[DAEMON]["thread_cpu"]
        lines += [f"  {name:<26} {cpu:>10.1f}"
                  for name, cpu in sorted(threads.items(), key=lambda thread: -thread[1])]
    return lines


def compared(before, after):
    """Each role's figures in both measurements. Each process's share goes
    beside the totals, since the number of processes can differ too."""
    lines = [f"{'role':<28} {'count':>11} {'cpu ms/s':>19} {'each':>13} {'MiB':>17} {'each':>13}"]
    named = {**before, **after}
    rows = [(name, before.get(name), after.get(name)) for name in named]
    rows.sort(key=lambda row: -max(side["cpu"] for side in row[1:] if side))
    rows.append(("all", total(before), total(after)))

    def pair(sides, value, spec):
        return " → ".join(format(value(side), spec) if side and side["count"] else "-"
                          for side in sides)
    for name, *sides in rows:
        lines.append(f"{name:<28} {pair(sides, lambda s: s['count'], 'd'):>11} "
                     f"{pair(sides, lambda s: s['cpu'], '.1f'):>19} "
                     f"{pair(sides, lambda s: s['cpu'] / s['count'], '.1f'):>13} "
                     f"{pair(sides, lambda s: s['kib'] / 1024, '.1f'):>17} "
                     f"{pair(sides, lambda s: s['kib'] / 1024 / s['count'], '.1f'):>13}")
    return lines


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--duration", type=float, default=30,
                        help="seconds between the two samples (default 30)")
    parser.add_argument("--state-dir", type=Path,
                        help="count only this state directory's daemon and the processes naming it")
    parser.add_argument("--save", type=Path, metavar="FILE", help="also write the figures to FILE")
    parser.add_argument("--against", type=Path, metavar="FILE",
                        help="compare with the figures --save wrote to FILE")
    options = parser.parse_args()
    if options.duration <= 0:
        parser.error("--duration must be positive")
    if not PROC.joinpath("self/stat").exists():
        sys.exit("this needs Linux's /proc")
    earlier = json.loads(options.against.read_text()) if options.against else None
    before, began = sample(options.state_dir), time.monotonic()
    time.sleep(options.duration)
    after, ended = sample(options.state_dir), time.monotonic()
    roles = usage(before, after, ended - began)
    if not roles:
        sys.exit("no Shoal process runs")
    print("\n".join(report(roles) if earlier is None else compared(earlier, roles)))
    if options.save:
        options.save.write_text(json.dumps(roles, indent=1))


if __name__ == "__main__":
    main()
