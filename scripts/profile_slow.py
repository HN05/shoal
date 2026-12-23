#!/usr/bin/env python3
"""Sum the daemon's slow record: which work costs most, and where it goes.

`shoal daemon slow` lists single slow units. This groups them by what they
did, and shows how much of each group's time its steps explain. Time no step
explains is mostly the daemon's own computing, which nothing else in the
record points at.

  shoal daemon slow --json | python3 scripts/profile_slow.py
  python3 scripts/profile_slow.py saved.json --top 10"""
import argparse
import collections
import json
import sys


def unexplained(unit):
    """The milliseconds of `unit` no step accounts for. Holding a gate is no
    explanation, since the unit computes and runs its other steps meanwhile."""
    spent = sum(kind["ms"] for kind in unit["kinds"] if kind["kind"] != "gate_hold")
    return max(0.0, unit["total_ms"] - spent)


def groups(record):
    """The units of `record` by kind and subject, the costliest first."""
    found = {}
    for unit in record:
        group = found.setdefault((unit["kind"], unit["subject"]), {
            "units": 0, "total": 0.0, "unexplained": 0.0, "kinds": collections.Counter()})
        group["units"] += 1
        group["total"] += unit["total_ms"]
        group["unexplained"] += unexplained(unit)
        for kind in unit["kinds"]:
            group["kinds"][kind["kind"]] += kind["ms"]
    return sorted(found.items(), key=lambda entry: -entry[1]["total"])


def steps(record, kind):
    """How often each source of `kind`'s steps ran and for how long, the
    costliest first. Each unit keeps only its slowest steps."""
    found = collections.defaultdict(lambda: [0, 0.0])
    for unit in record:
        for step in unit["steps"]:
            if step["kind"] == kind:
                found[step["source"]][0] += 1
                found[step["source"]][1] += step["ms"]
    return sorted(found.items(), key=lambda entry: -entry[1][1])


def report(record, top):
    seconds = max(unit["ended"] for unit in record) - min(unit["ended"] for unit in record)
    lines = [f"{len(record)} slow units over {seconds} s", "",
             f"{'units':>6} {'total ms':>10} {'avg ms':>8} {'unexplained':>12}  work"]
    for (kind, subject), group in groups(record)[:top]:
        lines.append(f"{group['units']:>6} {group['total']:>10.0f} "
                     f"{group['total'] / group['units']:>8.0f} {group['unexplained']:>12.0f}"
                     f"  {kind} {subject}")
        lines.append(" " * 42 + ", ".join(
            f"{name} {ms:.0f}" for name, ms in group["kinds"].most_common() if ms >= 1))
    lines += ["", f"{'runs':>6} {'total ms':>10} {'avg ms':>8}  on the store's thread"]
    lines += [f"{runs:>6} {ms:>10.0f} {ms / runs:>8.1f}  {source}"
              for source, (runs, ms) in steps(record, "store_run")[:top]]
    return lines


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("record", nargs="?", type=argparse.FileType(), default=sys.stdin,
                        help="what `shoal daemon slow --json` printed (default: standard input)")
    parser.add_argument("--top", type=int, default=15, help="rows to show (default 15)")
    options = parser.parse_args()
    record = json.load(options.record)
    if not record:
        sys.exit("the record holds no slow unit")
    print("\n".join(report(record, options.top)))


if __name__ == "__main__":
    main()
