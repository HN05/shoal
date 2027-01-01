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
    if options.policy is not None:
        command += ["--policy", options.policy]
    if options.delay_seconds is not None:
        command += ["--delay-seconds", str(options.delay_seconds)]
    if options.forecasting_seconds is not None:
        command += ["--forecasting-seconds", str(options.forecasting_seconds)]
    if options.paging_mib is not None:
        command += ["--paging-mib", str(options.paging_mib)]
    if options.pause_frees is not None:
        command += ["--pause-frees", str(options.pause_frees)]
    command += [f"--{flag}" for flag in ("tokens", "ramped", "follow", "fitting") if getattr(options, flag)]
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
    parser.add_argument("--fitting", action="store_true",
                        help="leave out the runs that alone hold more than --critical-gib, "
                             "which admission by estimates would stop each time they start")


def add_policy_option(parser, choices):
    parser.add_argument("--policy", choices=choices,
                        help="what starts and stops builds: the daemon's admission by estimates, "
                             "the default, feedback, by what the machine is doing, or planned, "
                             "by what each build is forecast to need over time")


def add_reaction_options(parser):
    """Add how the simulated machine answers Shoal, which without them it
    does at once."""
    parser.add_argument("--delay-seconds", type=int,
                        help="how long a pause or stop takes to free memory")
    parser.add_argument("--forecasting-seconds", type=int,
                        help="how long planned starts take to make each forecast, one after another")
    parser.add_argument("--paging-mib", type=int,
                        help="the MiB a second that move between RAM and swap; "
                             "without it a pause moves all at once")
    parser.add_argument("--pause-frees", type=float,
                        help="the share of a paused run's memory that can leave RAM, 1 by default")
    parser.add_argument("--tokens", action="store_true",
                        help="let feedback take jobserver tokens back; the replay does not model "
                             "the grants of admission by estimates")
    parser.add_argument("--ramped", action="store_true",
                        help="have memory rise evenly over each step of a curve, rather than jump "
                             "at its start")
    parser.add_argument("--follow", action="store_true",
                        help="have each command arrive as long after its space's agent started or "
                             "its space's last command ended as recorded")


def parse(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    add_replay_options(parser)
    add_policy_option(parser, ["estimates", "feedback", "planned"])
    add_reaction_options(parser)
    parser.add_argument("--json", action="store_true", help="print JSON")
    return parser.parse_args(argv)


def main(argv):
    options = parse(argv)
    copy_store(options.store, COPY)
    return subprocess.run(replay_command(COPY, options), cwd=ROOT, check=False).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
