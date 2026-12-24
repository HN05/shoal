"""Check the Quint specs a branch changes, directly, through a spec they
import or through their corpus of traces, or every spec without a base."""
import argparse
import posixpath
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

from affected_packages import changed_paths
from spec_traces import spec_of, stale
import space_guards

TESTS = re.compile(r"^\s*run\s+\w+Test\b", re.MULTILINE)
INVARIANTS = re.compile(r"^\s*val\s+invariants\b", re.MULTILINE)
# A trace long enough for a composed spec's operations to end between the
# failures that interrupt them.
SIMULATION = ["--max-steps", "80", "--max-samples", "20000"]
# Strings come first, so that a comment marker inside a string stays part
# of it.
TOKEN = re.compile(r'"[^"]*"|//[^\n]*|/\*.*?\*/|\w+|\S', re.DOTALL)
# The workflow pins the CI image and so Quint's version.
CHECK_INPUTS = (".forgejo/workflows/ci.yml", "scripts/check_specs.py", "scripts/spec_traces.py",
                "scripts/quint_traces.py")


def quint_files():
    listed = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "*.qnt"],
        check=True, stdout=subprocess.PIPE, text=True).stdout
    paths = sorted({path for path in listed.split("\0") if path})
    return {path: open(path, encoding="utf-8").read() for path in paths}


def imports(path, text):
    """The repository paths of the files the Quint file at *path* imports. An
    import's path is relative to the importing file and has no extension."""
    directory = posixpath.dirname(path)
    return [posixpath.normpath(posixpath.join(directory, f"{target}.qnt"))
            for target in import_sources(text)]


def import_sources(text):
    tokens = [token for token in TOKEN.findall(text) if not token.startswith(("//", "/*"))]
    sources = []
    for start, token in enumerate(tokens):
        if token != "import":
            continue
        for position in range(start + 1, len(tokens) - 1):
            if tokens[position] == "import":
                break
            if tokens[position] == "from" and tokens[position + 1].startswith('"'):
                sources.append(tokens[position + 1].strip('"'))
                break
    return sources


def reads(path, files):
    read, pending = set(), [path]
    while pending:
        current = pending.pop()
        if current not in read:
            read.add(current)
            pending.extend(imports(current, files.get(current, "")))
    return read


def selected(changed, files):
    """The paths of *files* that read a file of *changed*, or all of them when
    *changed* is None or holds a check input."""
    if changed is None or any(path in CHECK_INPUTS for path in changed):
        return sorted(files)
    if "scripts/space_guards.py" in changed or str(space_guards.CASES) in changed:
        changed = [*changed, space_guards.SPEC]
    changed = set(changed) | {spec_of(path) for path in changed}
    return sorted(path for path in files if reads(path, files) & changed)


def commands(path, text):
    """A module that only declares what specs import has neither tests nor
    invariants."""
    planned = [["quint", "typecheck", path]]
    if TESTS.search(text):
        planned.append(["quint", "test", path])
    if INVARIANTS.search(text):
        planned.append(["quint", "run", path, "--invariant", "invariants", *SIMULATION])
    if path == space_guards.SPEC:
        planned.append([sys.executable, "scripts/space_guards.py", "--check"])
    return planned


def check(path, text):
    """(passed, output) of *path*'s commands, run until one fails. A violation
    prints the seed that repeats it."""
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



def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--base", default="",
                        help="the commit a PR's branch is compared with; empty checks every spec")
    arguments = parser.parse_args()
    files = quint_files()
    paths = selected(changed_paths(arguments.base) if arguments.base else None, files)
    if not paths:
        print("the change touches no spec: skipping the check")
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
