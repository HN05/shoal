"""Print the steps ci.yml's crates job runs for the commits since a base, one
per line:

- `check <package>`: `cargo check` of the package alone for the host's musl
  target.
- `wasm <package>`: the same for wasm32-unknown-unknown, for a package whose
  manifest sets `wasm32 = true` under `[package.metadata.shoal]`.
- `ownership` and `allocator <package>`: the musl tests of the ownership
  module and of the allocator of the package's binary.

docs/ci.md says which steps a PR and a push to main run."""
import argparse
import subprocess
from pathlib import Path, PurePosixPath
import tomllib

from affected_packages import ALL, Workspace, cargo_metadata, changed_paths, under

LOCKFILE = "Cargo.lock"
# Paths every package's build reads; one ending in `/` is a directory.
DEPENDENCIES = ("Cargo.toml", LOCKFILE, ".cargo/")
# What the job runs: a PR that changes it runs every step, so it shows the
# job still works.
JOB = (
    ".forgejo/workflows/ci.yml",
    ".forgejo/scripts/fetch-base.sh",
    ".forgejo/scripts/lock-target-dir.sh",
    ".forgejo/scripts/rustc-checksums.sh",
    "scripts/crates_checks.py",
    "scripts/affected_packages.py",
)
# Each musl test, with the paths of the code it tests.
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
    """The sorted names of *metadata*'s members marked for wasm32."""
    members = set(metadata["workspace_members"])
    return sorted(package["name"] for package in metadata["packages"]
                  if package["id"] in members
                  and ((package.get("metadata") or {}).get("shoal") or {}).get("wasm32") is True)


def touches(paths, prefixes):
    return any(under(path, prefix) for path in paths for prefix in prefixes)


def test_only(workspace, owner, path):
    """Whether *path*, a file of the package *owner*, serves only its tests."""
    root = "" if owner == workspace.root else workspace.directories[owner][0]
    parts = PurePosixPath(path[len(root):]).parts
    return TEST_DIRECTORY in parts[:-1] or parts[-1] == TEST_MODULE


def build_paths(workspace, paths):
    """The paths of *paths* that a package's own build reads."""
    return [path for path in paths
            if (owner := workspace.owner(path)) is not None and not test_only(workspace, owner, path)]


def built(workspace, paths):
    """The sorted packages whose own build changes with *paths*."""
    return sorted({workspace.owner(path) for path in build_paths(workspace, paths)})


def reached(workspace, paths):
    """The sorted packages whose own build changes with *paths*, and those
    that depend on them."""
    affected = workspace.affected(build_paths(workspace, paths))
    return sorted(workspace.directories) if affected == ALL else affected


def checks(musl, wasm):
    return [f"check {package}" for package in musl] + [f"wasm {package}" for package in wasm]


def steps(workspace, wasm, paths, pull_request):
    """The steps for changes to *paths*, or for everything when *paths* is
    None. *wasm* names the packages marked for wasm32."""
    every_package = sorted(workspace.directories)
    if paths is None or touches(paths, JOB):
        return checks(every_package, wasm) + list(MUSL_TESTS)
    dependencies = touches(paths, DEPENDENCIES)
    tests = [test for test, code in MUSL_TESTS.items()
             if touches(paths, code) or (dependencies and not pull_request)]
    if dependencies or not pull_request:
        return checks(every_package, wasm) + tests
    # A dependency's change can break a wasm build, such as with code only
    # Unix builds, that no musl check sees: a PR checks every wasm package
    # it reaches.
    return checks(built(workspace, paths),
                  [package for package in reached(workspace, paths) if package in wasm]) + tests


def external_packages(lockfile):
    """The format and the packages from outside the workspace that
    *lockfile*, a Cargo.lock's text, records: the workspace's own carry no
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
    """Cargo.lock's text at the merge base of *base* and HEAD, or None."""
    merge_base = subprocess.run(["git", "merge-base", base, "HEAD"],
                                check=True, capture_output=True, text=True).stdout.strip()
    shown = subprocess.run(["git", "show", f"{merge_base}:{LOCKFILE}"], capture_output=True, text=True)
    return shown.stdout if shown.returncode == 0 else None


def changes(base):
    """The paths the commits since *base* change that the steps read, or
    None when Git finds no merge base with *base*."""
    paths = changed_paths(base)
    if paths is None or LOCKFILE not in paths:
        return paths
    head = Path(LOCKFILE)
    return without_member_lockfile_edit(paths, lockfile_at(base),
                                        head.read_text() if head.is_file() else None)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("base", nargs="?", help="the commit the change is compared with")
    parser.add_argument("--pull-request", action="store_true",
                        help="choose the steps for a PR rather than a push to main")
    arguments = parser.parse_args()
    metadata = cargo_metadata()
    paths = changes(arguments.base) if arguments.base else None
    for step in steps(Workspace.from_metadata(metadata), wasm_packages(metadata), paths,
                      arguments.pull_request):
        print(step)


if __name__ == "__main__":
    main()
