#!/usr/bin/env python3
"""Replay the work several machines' stores recorded, with the hub placing
their pooled starts and CI jobs under each placement policy, and print how
long that work waited and ran under each.

Give each machine its name, the memory below its warning threshold its work
may use, its cores, and its store or a copy of it. Copy another machine's
store here first. The stores must have the shape this checkout reads:

  python3 scripts/replay_network.py --machine laptop 24 8 ~/.local/state/shoal/state.db \\
      --machine server 96 32 server-state.db
  python3 scripts/replay_network.py --machine laptop 24 8 laptop.db --machine mac 48 12 mac.db \\
      --intermittent laptop --agent-cores 0.5 --hours 72 --json"""
import argparse
import subprocess
import sys
import tempfile
from pathlib import Path

from store_copy import copy_store

ROOT = Path(__file__).resolve().parent.parent
COPIES = ROOT / "target" / "replay" / "network"


def replay_command(copies, options):
    command = ["cargo", "run", "--quiet", "--release", "-p", "shoal-agents",
               "--example", "replay_network", "--"]
    for (name, gib, cores, _), copy in zip(options.machine, copies):
        command += ["--machine", f"{name}:{gib}:{cores}:{copy}"]
    for name in options.intermittent:
        command += ["--intermittent", name]
    if options.agent_cores is not None:
        command += ["--agent-cores", str(options.agent_cores)]
    command += ["--estimates", options.estimates, "--hours", str(options.hours)]
    if options.json:
        command.append("--json")
    return command


def parse(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--machine", nargs=4, action="append", required=True,
                        metavar=("NAME", "GIB", "CORES", "STORE"),
                        help="a machine: its name, the memory its work may use, its cores "
                             "and its state.db")
    parser.add_argument("--intermittent", action="append", default=[], metavar="NAME",
                        help="a machine that is not always on")
    parser.add_argument("--agent-cores", type=float,
                        help="the cores each running agent loads its machine's CPU with, "
                             "the replay's estimate by default")
    parser.add_argument("--estimates", choices=["calibrated", "recorded"], default="calibrated",
                        help="the estimates work counts at")
    parser.add_argument("--hours", type=int, default=24,
                        help="how far before the latest recorded start to replay from")
    parser.add_argument("--json", action="store_true", help="print JSON")
    options = parser.parse_args(argv)
    names = [name for name, _, _, _ in options.machine]
    if len(set(names)) != len(names):
        parser.error("each --machine needs a name of its own")
    if any(":" in name for name in names):
        parser.error("a --machine name holds no ':', which separates the replay's fields")
    return options


def copy_paths(options, directory):
    # Name the copies by position in a directory of this run: a machine's
    # name is only a label, copy_store replaces whatever file it writes to,
    # and no input can lie in a directory made after the options named it.
    return [directory / f"machine-{index}.db" for index in range(len(options.machine))]


def main(argv):
    options = parse(argv)
    COPIES.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=COPIES) as directory:
        copies = copy_paths(options, Path(directory))
        for (_, _, _, store), copy in zip(options.machine, copies):
            copy_store(store, copy)
        return subprocess.run(replay_command(copies, options), cwd=ROOT, check=False).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
