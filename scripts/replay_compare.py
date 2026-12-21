#!/usr/bin/env python3
"""Replay one copy of a machine's store with the default branch's queue and
with this checkout's, and print each metric of the two replays side by side
with the difference, the scorecard's first.

It builds the replay of both, so run it through shoal run, from the
workspace whose change it measures. Both replays take this checkout's
options, so a branch that adds an option compares only with a base that has
it:

  shoal run -- python3 scripts/replay_compare.py ~/.local/state/shoal/state.db --memory-gib 48
  shoal run -- python3 scripts/replay_compare.py copy.db --memory-gib 48 --hours 6 --base v0.28.7"""
import argparse
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

from replay_queue import COPY, ROOT, add_replay_options, replay_command
from store_copy import copy_store

BASES = ROOT / "target" / "replay" / "base"
# Shared by every base, so a later base rebuilds only what changed.
BASE_TARGET = ROOT / "target" / "replay" / "base-target"


def parse(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    add_replay_options(parser)
    parser.add_argument("--base", help="the commit to compare with; the default branch by default")
    options = parser.parse_args(argv)
    options.json = True
    return options


def default_branch():
    result = subprocess.run(
        ["git", "-C", str(ROOT), "symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
        capture_output=True, text=True, check=False)
    return result.stdout.strip() or "origin/main"


def exported(ref):
    """The files of `ref`'s commit in a directory of their own, the only
    export kept."""
    commit = subprocess.run(
        ["git", "-C", str(ROOT), "rev-parse", "--verify", f"{ref}^{{commit}}"],
        capture_output=True, text=True, check=True).stdout.strip()
    directory = BASES / commit
    if not directory.exists():
        export(commit, directory)
    for other in BASES.iterdir():
        if other != directory:
            shutil.rmtree(other, ignore_errors=True)
    return directory


def export(commit, directory):
    partial = directory.with_name(f"{commit}.partial")
    shutil.rmtree(partial, ignore_errors=True)
    partial.mkdir(parents=True)
    archive = subprocess.Popen(["git", "-C", str(ROOT), "archive", commit], stdout=subprocess.PIPE)
    # -m stamps the files now: with the commit's time, cargo would take the
    # shared target's build of a later base as fresh.
    subprocess.run(["tar", "-x", "-m", "-C", str(partial)], stdin=archive.stdout, check=True)
    archive.stdout.close()
    if archive.wait() != 0:
        raise subprocess.CalledProcessError(archive.returncode, ["git", "archive", commit])
    partial.rename(directory)


def replayed(checkout, options, target=None):
    """What the replay that `checkout` builds printed."""
    env = dict(os.environ)
    if target is not None:
        env["CARGO_TARGET_DIR"] = str(target)
    output = subprocess.run(replay_command(COPY, options), cwd=checkout, env=env,
                            stdout=subprocess.PIPE, text=True, check=True).stdout
    return json.loads(output)


def metrics(value, path=()):
    """Each number of `value` by its dotted path, leaving out time series."""
    if isinstance(value, dict):
        for key, inner in value.items():
            if key != "series":
                yield from metrics(inner, (*path, str(key)))
    elif isinstance(value, (int, float)) and not isinstance(value, bool):
        yield ".".join(path), value


def number(value, signed=False):
    if value is None:
        return "-"
    sign = "+" if signed else ""
    return f"{value:{sign}d}" if isinstance(value, int) else f"{value:{sign}.3f}"


def table(base, head):
    """The metrics of the `base` and `head` reports side by side, with the
    difference, as lines whose columns line up."""
    base, head = dict(metrics(base)), dict(metrics(head))
    names = list(base) + [name for name in head if name not in base]
    rows = [("metric", "base", "head", "difference")]
    for name in names:
        before, after = base.get(name), head.get(name)
        difference = after - before if before is not None and after is not None else None
        rows.append((name, number(before), number(after), number(difference, signed=True)))
    widths = [max(len(row[column]) for row in rows) for column in range(4)]
    lines = []
    for row in rows:
        cells = [row[0].ljust(widths[0])] + [cell.rjust(width) for cell, width in zip(row[1:], widths[1:])]
        lines.append("  ".join(cells))
    return "\n".join(lines) + "\n"


def sections(base, head):
    """The scorecards of what the replays of `base` and `head` printed side
    by side, then their whole reports; a base without a scorecard shows
    none."""
    scorecards = table(base.get("scorecard", {}), head.get("scorecard", {}))
    return f"Scorecard\n{scorecards}\nReplay\n{table(base['replay'], head['replay'])}"


def main(argv):
    options = parse(argv)
    base = options.base or default_branch()
    try:
        copy_store(options.store, COPY)
    except subprocess.CalledProcessError as error:
        print(f"Copying {options.store} failed with exit status {error.returncode}.",
              file=sys.stderr)
        return 1
    try:
        exported_base = exported(base)
    except subprocess.CalledProcessError as error:
        print(f"Exporting {base} failed: {error.stderr or error}", file=sys.stderr)
        return 1
    reports = []
    for name, checkout, target in [(base, exported_base, BASE_TARGET), ("this checkout", ROOT, None)]:
        try:
            reports.append(replayed(checkout, options, target))
        except subprocess.CalledProcessError as error:
            hint = " The base may lack an option this checkout passes to the replay."
            print(f"The replay of {name} failed with exit status {error.returncode}."
                  + (hint if checkout != ROOT else ""), file=sys.stderr)
            return 1
    print(f"base: {base}, head: this checkout")
    print(sections(*reports), end="")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
