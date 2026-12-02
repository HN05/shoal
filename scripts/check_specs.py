"""Check the Quint specs of the packages a branch can affect, or every spec
without a base: typecheck each, run its tests, simulate it against its
`invariants`, and check that its corpus of traces is current, the specs in
parallel. docs/design/states.md describes the
specs, and docs/ci.md the job that runs this."""
import argparse
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

from affected_packages import ALL, Workspace, cargo_metadata, changed_paths
from spec_traces import stale

# A spec's tests are its runs whose names end in `Test`.
TESTS = re.compile(r"^\s*run\s+\w+Test\b", re.MULTILINE)
INVARIANTS = re.compile(r"^\s*val\s+invariants\b", re.MULTILINE)
SIMULATION = ["--max-steps", "40", "--max-samples", "20000"]


def spec_owner(workspace, path):
    """The package whose `specs/` directory holds *path*, or None."""
    owner = workspace.owner(path)
    if owner is None:
        return None
    return owner if any(path.startswith(f"{directory}specs/")
                        for directory in workspace.directories[owner]) else None


def quint_files():
    """Each Quint file Git tracks or would track, with its text."""
    listed = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "*.qnt"],
        check=True, stdout=subprocess.PIPE, text=True).stdout
    paths = sorted({path for path in listed.split("\0") if path})
    return {path: open(path, encoding="utf-8").read() for path in paths}


def selected(workspace, affected, files):
    """The paths of *files*, a map of Quint paths to their texts, that belong
    to the *affected* packages, or all of them for `ALL`."""
    return sorted(path for path in files
                  if affected == ALL or spec_owner(workspace, path) in affected)


def commands(path, text):
    """The Quint commands that check the spec at *path*, in order. A module
    that only declares what specs import has neither tests nor invariants."""
    planned = [["quint", "typecheck", path]]
    if TESTS.search(text):
        planned.append(["quint", "test", path])
    if INVARIANTS.search(text):
        planned.append(["quint", "run", path, "--invariant", "invariants", *SIMULATION])
    return planned


def check(path, text):
    """Runs *path*'s commands until one fails, and returns whether all
    passed with what they printed. A violation prints the seed that repeats
    it."""
    printed = []
    for command in commands(path, text):
        printed.append(f"$ {' '.join(command)}")
        ran = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        printed.append(ran.stdout)
        if ran.returncode != 0:
            return False, "\n".join(printed)
    outdated = stale(path)
    if outdated:
        printed.append(f"the spec no longer writes {', '.join(outdated)} of its corpus; "
                       f"`python3 scripts/spec_traces.py corpus {path}` writes it anew")
    return not outdated, "\n".join(printed)


def affected_packages(workspace, base):
    """`ALL` without a base or a merge base with it, else the packages of
    *workspace* that the branch can affect."""
    paths = changed_paths(base) if base else None
    return ALL if paths is None else workspace.affected(paths)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", default="",
                        help="the commit a PR's branch is compared with; empty checks every spec")
    arguments = parser.parse_args()
    workspace = Workspace.from_metadata(cargo_metadata())
    files = quint_files()
    paths = selected(workspace, affected_packages(workspace, arguments.base), files)
    if not paths:
        print("the change affects no package with a spec: skipping the check")
        return
    with ThreadPoolExecutor(max_workers=len(paths)) as pool:
        results = list(pool.map(lambda path: (path, *check(path, files[path])), paths))
    failed = []
    for path, passed, printed in results:
        print(f"::group::{path}\n{printed}\n::endgroup::")
        if not passed:
            failed.append(path)
    for path in failed:
        print(f"::error file={path}::{path} fails its check; its log above says how",
              file=sys.stderr)
    if failed:
        sys.exit(1)


if __name__ == "__main__":
    main()
