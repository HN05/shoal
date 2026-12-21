#!/usr/bin/env python3
"""Replay the work a machine's store recorded through the agent queue's
ranking and admission, and print how long work waited and for what, and
what it used of the machine.

The store must have the shape this checkout reads, so run it from the
release the machine runs, or after the machine upgraded. The machine has
this machine's cores unless --cores says otherwise.
scripts/replay_compare.py compares a branch with the default branch:

  python3 scripts/replay_queue.py ~/.local/state/shoal/state.db --memory-gib 48
  python3 scripts/replay_queue.py copy.db --memory-gib 48 --critical-gib 56 --estimates recorded
  python3 scripts/replay_queue.py copy.db --memory-gib 48 --cores 16 --hours 6 --json"""
import argparse
import os
import subprocess
import sys
from pathlib import Path

from store_copy import copy_store

ROOT = Path(__file__).resolve().parent.parent
COPY = ROOT / "target" / "replay" / "state.db"


def replay_command(copy, options):
    command = ["cargo", "run", "--quiet", "--release", "-p", "shoal-agents",
               "--example", "replay", "--",
               "--store", str(copy),
               "--memory-gib", str(options.memory_gib),
               "--critical-gib", str(options.critical_gib or options.memory_gib),
               "--cores", str(options.cores),
               "--estimates", options.estimates,
               "--hours", str(options.hours)]
    if options.agent_cores is not None:
        command += ["--agent-cores", str(options.agent_cores)]
    if options.ram_gib is not None:
        command += ["--ram-gib", str(options.ram_gib)]
    if options.swap_gib is not None:
        command += ["--swap-gib", str(options.swap_gib)]
    if options.load is not None:
        command += ["--load", options.load]
    if options.json:
        command.append("--json")
    return command


def add_replay_options(parser):
    """Add the options of the machine and the replay to `parser`."""
    parser.add_argument("store", help="the machine's state.db, or a copy of it")
    parser.add_argument("--memory-gib", type=int, required=True,
                        help="the memory below the warning threshold the machine's work may use")
    parser.add_argument("--critical-gib", type=int,
                        help="the memory past which protection stops work; --memory-gib by default")
    parser.add_argument("--ram-gib", type=int,
                        help="the memory of running work past which the kernel swaps; "
                             "without it, pauses swap without limit and nothing is killed")
    parser.add_argument("--swap-gib", type=int,
                        help="the swap on disk, past which with --ram-gib the kernel's OOM "
                             "killer kills the run that holds the most; none by default")
    parser.add_argument("--load", choices=["light", "balanced", "full"],
                        help="the machine's load, which sets how its work may use swap; "
                             "balanced by default")
    parser.add_argument("--cores", type=int, default=os.cpu_count(),
                        help="the machine's cores; this machine's by default")
    parser.add_argument("--agent-cores", type=float,
                        help="the cores each running agent loads the CPU with, "
                             "the replay's estimate by default")
    parser.add_argument("--estimates", choices=["calibrated", "recorded"], default="calibrated",
                        help="the estimates work counts at")
    parser.add_argument("--hours", type=int, default=24,
                        help="how far before the latest recorded start to replay from")


def parse(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    add_replay_options(parser)
    parser.add_argument("--json", action="store_true", help="print JSON")
    return parser.parse_args(argv)


def main(argv):
    options = parse(argv)
    copy_store(options.store, COPY)
    return subprocess.run(replay_command(COPY, options), cwd=ROOT, check=False).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
