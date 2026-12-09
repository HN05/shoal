#!/usr/bin/env python3
"""Replay the work a machine's store recorded through the agent queue's
ranking and admission, and print how long work waited and for what.

It copies the store, which may be a running daemon's, into `target/replay`,
then runs the replay of the `shoal-agents` package over the copy. The store
must have the shape this checkout reads, so run it from the release the
machine runs, or after the machine upgraded.

`--memory-gib` gives the memory below the warning threshold that the
machine's work may use, and `--critical-gib` the memory past which protection
stops work, which the store does not record. `--estimates recorded` counts
work at the estimates the queue recorded, which a stop never raises, instead
of calibrating them as the daemon now does. Running it from two checkouts
over the same copy compares a changed policy with the current one:

  python3 scripts/replay_queue.py ~/.local/state/shoal/state.db --memory-gib 48
  python3 scripts/replay_queue.py copy.db --memory-gib 48 --critical-gib 56 --estimates recorded
  python3 scripts/replay_queue.py copy.db --memory-gib 48 --hours 6 --json

`docs/design/queue.md` says what the queue records and what the replay
models.
"""
import argparse
import sqlite3
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
COPY = ROOT / "target" / "replay" / "state.db"


def copy_store(store, copy):
    """Copy the SQLite database *store* into *copy*, consistently even while
    a daemon writes it, without changing it."""
    copy.parent.mkdir(parents=True, exist_ok=True)
    copy.unlink(missing_ok=True)
    source = sqlite3.connect(f"{Path(store).resolve().as_uri()}?mode=ro", uri=True)
    try:
        target = sqlite3.connect(copy)
        try:
            source.backup(target)
        finally:
            target.close()
    finally:
        source.close()


def replay_command(copy, options):
    """The command that replays the store *copy* as *options* ask."""
    command = ["cargo", "run", "--quiet", "--release", "-p", "shoal-agents",
               "--example", "replay", "--",
               "--store", str(copy),
               "--memory-gib", str(options.memory_gib),
               "--critical-gib", str(options.critical_gib or options.memory_gib),
               "--estimates", options.estimates,
               "--hours", str(options.hours)]
    if options.json:
        command.append("--json")
    return command


def parse(argv):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("store", help="the machine's state.db, or a copy of it")
    parser.add_argument("--memory-gib", type=int, required=True,
                        help="the memory below the warning threshold the machine's work may use")
    parser.add_argument("--critical-gib", type=int,
                        help="the memory past which protection stops work; --memory-gib by default")
    parser.add_argument("--estimates", choices=["calibrated", "recorded"], default="calibrated",
                        help="the estimates work counts at")
    parser.add_argument("--hours", type=int, default=24,
                        help="how far before the latest recorded start to replay from")
    parser.add_argument("--json", action="store_true", help="print JSON")
    return parser.parse_args(argv)


def main(argv):
    options = parse(argv)
    copy_store(options.store, COPY)
    return subprocess.run(replay_command(COPY, options), cwd=ROOT, check=False).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
