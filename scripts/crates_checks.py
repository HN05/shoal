"""Print the steps ci.yml's crates job, or with `--musl-tests` its musl-tests
job, runs for the commits since a base, one per line:

- `check <package>`: `cargo check` of the package alone for the host's musl
  target.
- `check-tests <package>`: `cargo check --tests` of the package alone for musl.
- `wasm <package>`: `cargo check` for wasm32-unknown-unknown, for a package whose
  manifest sets `wasm32 = true` under `[package.metadata.shoal]`.
- `ownership` and `allocator <package>`: the musl tests of the ownership
  module and of the allocator of the package's binary."""
import argparse
import subprocess
from pathlib import Path, PurePosixPath
import tomllib

from affected_packages import ALL, Workspace, cargo_metadata, changed_paths, under

LOCKFILE = "Cargo.lock"
# One ending in `/` is a directory.
DEPENDENCIES = ("Cargo.toml", LOCKFILE, ".cargo/")
# A PR that changes the job runs every step, so it shows the job still works.
JOB = (
    ".forgejo/workflows/ci.yml",
    ".forgejo/scripts/ci-toolchain.sh",
    ".forgejo/scripts/fetch-base.sh",
    ".forgejo/scripts/lock-target-dir.sh",
    ".forgejo/scripts/rustc-checksums.sh",
    "scripts/crates_checks.py",
    "scripts/affected_packages.py",
)
MUSL_TESTS = {
    "ownership": ("crates/shoal-daemon-base/src/ownership.rs", "crates/shoal-daemon-base/src/ownership/"),
    "allocator shoal": ("src/",),
    "allocator quay": ("crates/quay/src/",),
}
# What `cargo check` leaves out of a package: a `tests` directory, at its top
# or among its modules, and a module's sibling `tests.rs`.
TEST_DIRECTORY = "tests"
TEST_MODULE = "tests.rs"


def wasm_packages(metadata):
    members = set(metadata["workspace_members"])
    return sorted(package["name"] for package in metadata["packages"]
                  if package["id"] in members
                  and ((package.get("metadata") or {}).get("shoal") or {}).get("wasm32") is True)


def touches(paths, prefixes):
    return any(under(path, prefix) for path in paths for prefix in prefixes)


def test_only(workspace, owner, path):
    root = "" if owner == workspace.root else workspace.directories[owner][0]
    parts = PurePosixPath(path[len(root):]).parts
    return TEST_DIRECTORY in parts[:-1] or parts[-1] == TEST_MODULE


def build_paths(workspace, paths):
    return [path for path in paths
            if (owner := workspace.owner(path)) is not None and not test_only(workspace, owner, path)]


def owners(workspace, paths):
    return sorted({owner for path in paths if (owner := workspace.owner(path)) is not None})


def reached(workspace, paths):
    affected = workspace.affected(paths)
    return sorted(workspace.directories) if affected == ALL else affected


def checks(production_packages, test_packages, wasm):
    return ([f"check {package}" for package in production_packages]
            + [f"check-tests {package}" for package in test_packages]
            + [f"wasm {package}" for package in wasm])


def steps(workspace, wasm, paths, pull_request):
    """The steps for changes to *paths*, or for everything when *paths* is
    None."""
    every_package = sorted(workspace.directories)
    if paths is None or touches(paths, JOB):
        return checks(every_package, every_package, wasm) + list(MUSL_TESTS)
    dependencies = touches(paths, DEPENDENCIES)
    tests = [test for test, code in MUSL_TESTS.items()
             if touches(paths, code) or (dependencies and not pull_request)]
    if dependencies or not pull_request:
        return checks(every_package, every_package, wasm) + tests
    production = build_paths(workspace, paths)
    return checks(owners(workspace, production), owners(workspace, paths),
                  [package for package in reached(workspace, production) if package in wasm]) + tests


def job_steps(chosen, musl_tests):
    """The steps of *chosen* that the musl-tests job runs when *musl_tests*,
    and otherwise those the crates job runs."""
    return [step for step in chosen if (step in MUSL_TESTS) == musl_tests]


def external_packages(lockfile):
    """The format and the packages from outside the workspace that the
    Cargo.lock text *lockfile* records: the workspace's own carry no
    `source`."""
    lock = tomllib.loads(lockfile)
    return lock.get("version"), sorted(
        (package for package in lock.get("package", []) if "source" in package), key=repr)


def without_member_lockfile_edit(paths, before, after):
    """*paths* without Cargo.lock when the lockfile texts *before* and
    *after* the change record the same external packages."""
    if before is None or after is None or external_packages(before) != external_packages(after):
        return paths
    return [path for path in paths if path != LOCKFILE]


def lockfile_at(base):
    merge_base = subprocess.run(["git", "merge-base", base, "HEAD"],
                                check=True, capture_output=True, text=True).stdout.strip()
    shown = subprocess.run(["git", "show", f"{merge_base}:{LOCKFILE}"], capture_output=True, text=True)
    return shown.stdout if shown.returncode == 0 else None


def changes(base):
    """The paths the commits since *base* change that the steps read, or None
    when Git finds no merge base with *base*."""
    paths = changed_paths(base)
    if paths is None or LOCKFILE not in paths:
        return paths
    head = Path(LOCKFILE)
    return without_member_lockfile_edit(paths, lockfile_at(base),
                                        head.read_text() if head.is_file() else None)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("base", nargs="?", help="the commit the change is compared with")
    parser.add_argument("--pull-request", action="store_true",
                        help="choose the steps for a PR rather than a push to main")
    parser.add_argument("--musl-tests", action="store_true",
                        help="print the musl tests rather than the checks")
    arguments = parser.parse_args()
    metadata = cargo_metadata()
    paths = changes(arguments.base) if arguments.base else None
    chosen = steps(Workspace.from_metadata(metadata), wasm_packages(metadata), paths,
                   arguments.pull_request)
    for step in job_steps(chosen, arguments.musl_tests):
        print(step)


if __name__ == "__main__":
    main()
