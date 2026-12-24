"""Check the Quint specs a branch changes, directly, through a spec they
import or through their corpus of traces, or every spec without a base.

A spec the branch changes is simulated with many traces. The others, which
a change of the check itself or `--brief` selects, get fewer."""
import argparse
import os
import posixpath
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

from affected_packages import changed_paths
from spec_traces import spec_of, stale
import space_guards

TESTS = re.compile(r"^\s*run\s+(\w+Test)\b", re.MULTILINE)
INVARIANTS = re.compile(r"^\s*val\s+invariants\b", re.MULTILINE)
# A trace long enough for a composed spec's operations to end between the
# failures that interrupt them.
STEPS = 80
SAMPLES = 20000
BRIEF_SAMPLES = 2000
# A test whose choices are random repeats this often. Quint runs one without
# choices once.
TEST_SAMPLES = 1000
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


def affected(changed, files):
    """The paths of *files* that read a file of *changed*."""
    if "scripts/space_guards.py" in changed or str(space_guards.CASES) in changed:
        changed = [*changed, space_guards.SPEC]
    changed = set(changed) | {spec_of(path) for path in changed}
    return {path for path in files if reads(path, files) & changed}


def samples(changed, files, brief):
    """The traces to simulate of each path of *files* to check. *changed* is
    None without a base."""
    if changed is None:
        return dict.fromkeys(files, BRIEF_SAMPLES if brief else SAMPLES)
    planned = dict.fromkeys(affected(changed, files), SAMPLES)
    if any(path in CHECK_INPUTS for path in changed):
        return {**dict.fromkeys(files, BRIEF_SAMPLES), **planned}
    return planned


def commands(path, text, traces, threads):
    """The commands that check *path*, which can run at once. `quint test` and
    `quint run` typecheck the spec themselves. A module that only declares
    what specs import has neither tests nor invariants."""
    planned = []
    tests = TESTS.findall(text)
    if tests:
        # Without a match, Quint also runs the tests of the specs it imports,
        # which their own checks run.
        planned.append(["quint", "test", path, "--max-samples", str(TEST_SAMPLES),
                        "--match", f"^({'|'.join(tests)})$"])
    if INVARIANTS.search(text):
        planned.append(["quint", "run", path, "--invariant", "invariants",
                        "--max-steps", str(STEPS), "--max-samples", str(traces),
                        "--n-threads", str(threads)])
    if path == space_guards.SPEC:
        planned.append([sys.executable, "scripts/space_guards.py", "--check"])
    return planned or [["quint", "typecheck", path]]


def run(command):
    """(passed, output) of *command*. A violation prints the seed that repeats
    it."""
    ran = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    return ran.returncode == 0, f"$ {' '.join(command)}\n{ran.stdout}"


def check_corpus(path):
    try:
        outdated = stale(path)
    except RuntimeError as error:
        return False, str(error)
    return not outdated, (f"the spec no longer writes {', '.join(outdated)} of its corpus; "
                          f"`python3 scripts/spec_traces.py corpus {path}` writes it anew"
                          if outdated else "")


def check(planned, files):
    """{path: (passed, output)} of the paths of *planned*, the traces to
    simulate of each."""
    cores = os.cpu_count() or 1
    threads = max(1, cores // len(planned))
    with ThreadPoolExecutor(max_workers=cores) as pool:
        # The largest specs take the longest, so they start first.
        order = sorted(planned, key=lambda path: len(files[path]), reverse=True)
        checks = {path: [*(pool.submit(run, command)
                           for command in commands(path, files[path], planned[path], threads)),
                         pool.submit(check_corpus, path)]
                  for path in order}
    results = {path: [ran.result() for ran in checks[path]] for path in sorted(checks)}
    return {path: (all(passed for passed, _ in ran), "\n".join(printed for _, printed in ran))
            for path, ran in results.items()}


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--base", default="",
                        help="the commit a PR's branch is compared with; empty checks every spec")
    parser.add_argument("--brief", action="store_true",
                        help=f"without a base, simulate {BRIEF_SAMPLES} traces of each spec "
                             f"instead of {SAMPLES}")
    arguments = parser.parse_args()
    files = quint_files()
    planned = samples(changed_paths(arguments.base) if arguments.base else None, files,
                      arguments.brief)
    if not planned:
        print("the change touches no spec: skipping the check")
        return
    failed = []
    for path, (passed, printed) in check(planned, files).items():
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
