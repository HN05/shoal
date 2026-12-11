#!/usr/bin/env python3
"""Write the curves of one key's runs, from a machine's store, as a fixture.

It copies the store, which may be a running daemon's, into `target/curves`,
then runs the `run_curves` example of the `shoal-daemon-base` package over
the copy. That prints, as JSON, each run the store keeps of the key, the
earliest ended first: its end, whether it was whole or the OOM killer hit it,
its peak memory, its duration and its curve. The store must have the shape
this checkout reads, so run it from the release the machine runs, or after
the machine upgraded.

`--repository` names the repository by its ID, path or name. The key is a
configured command's name, a CI job's workflow and name, the seed build, or
the exact arguments of `shoal run -- …`, which come last:

  python3 scripts/run_curves.py ~/.local/state/shoal/state.db --repository shoal --command test
  python3 scripts/run_curves.py copy.db --repository shoal \\
      --ci-job ci.yml 'rust (fmt, clippy, test)' --output rust.json
  python3 scripts/run_curves.py copy.db --repository shoal --argv cargo nextest run

`docs/design/queue.md`, under Curves, says what a curve holds.
"""
import argparse
import sqlite3
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
COPY = ROOT / "target" / "curves" / "state.db"


def copy_store(store, copy):
    """Copy the SQLite database *store* into *copy*, consistently even while
    a daemon writes it, without changing it. *store* must be another file
    than *copy*, which the copy replaces."""
    if Path(store).resolve() == Path(copy).resolve():
        raise ValueError(f"{store} is the copy itself; pass the store it copied")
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


def curves_command(copy, options):
    """The command that prints the curves of the key *options* name from the
    store *copy*."""
    command = ["cargo", "run", "--quiet", "-p", "shoal-daemon-base",
               "--example", "run_curves", "--",
               "--store", str(copy), "--repository", options.repository]
    if options.command is not None:
        command += ["--command", options.command]
    elif options.ci_job is not None:
        command += ["--ci-job", *options.ci_job]
    elif options.seed_build:
        command.append("--seed-build")
    else:
        command += ["--argv", *options.argv]
    return command


def parse(argv):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("store", help="the machine's state.db, or a copy of it")
    parser.add_argument("--repository", required=True, help="its ID, path or name")
    key = parser.add_mutually_exclusive_group(required=True)
    key.add_argument("--command", metavar="NAME", help="a configured command")
    key.add_argument("--ci-job", nargs=2, metavar=("WORKFLOW", "NAME"), help="a CI job")
    key.add_argument("--seed-build", action="store_true", help="the repository's seed build")
    key.add_argument("--argv", nargs=argparse.REMAINDER, metavar="WORD",
                     help="the arguments of `shoal run -- …`, last")
    parser.add_argument("--output", help="the fixture to write, else standard output")
    return parser.parse_args(argv)


def main(argv):
    options = parse(argv)
    try:
        copy_store(options.store, COPY)
    except ValueError as error:
        print(error, file=sys.stderr)
        return 2
    output = open(options.output, "w", encoding="utf-8") if options.output else None
    try:
        command = curves_command(COPY, options)
        return subprocess.run(command, cwd=ROOT, stdout=output, check=False).returncode
    finally:
        if output is not None:
            output.close()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
