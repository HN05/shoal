"""Print the steps that crates.yml, or with `--musl-tests` ci.yml's
musl-tests job, runs, one per line:

- `check <package>`: `cargo check` of the package alone for the host's musl
  target.
- `check-tests <package>`: `cargo check --tests` of the package alone for musl.
- `wasm <package>`: `cargo check` for wasm32-unknown-unknown, for a package whose
  manifest sets `wasm32 = true` under `[package.metadata.shoal]`.
- `ownership` and `allocator <package>`: the musl tests of the ownership
  module and of the allocator of the package's binary, as the commits since
  a base need."""
import argparse

from affected_packages import LOCKFILE, Workspace, build_changes, cargo_metadata, under

# One ending in `/` is a directory.
DEPENDENCIES = ("Cargo.toml", LOCKFILE, ".cargo/")
# A PR that changes the job runs every musl test, so it shows the job still works.
JOB = (
    ".forgejo/workflows/ci.yml",
    ".forgejo/scripts/ci-toolchain.sh",
    ".forgejo/scripts/fetch-base.sh",
    ".forgejo/scripts/lock-target-dir.sh",
    ".forgejo/scripts/musl-tests.sh",
    ".forgejo/scripts/rustc-checksums.sh",
    "scripts/crates_checks.py",
    "scripts/affected_packages.py",
)
MUSL_TESTS = {
    "ownership": ("crates/shoal-daemon-base/src/ownership.rs", "crates/shoal-daemon-base/src/ownership/"),
    "allocator shoal": ("src/",),
    "allocator quay": ("crates/quay/src/",),
}


def wasm_packages(metadata):
    members = set(metadata["workspace_members"])
    return sorted(package["name"] for package in metadata["packages"]
                  if package["id"] in members
                  and ((package.get("metadata") or {}).get("shoal") or {}).get("wasm32") is True)


def touches(paths, prefixes):
    return any(under(path, prefix) for path in paths for prefix in prefixes)


def crate_checks(workspace, wasm):
    every_package = sorted(workspace.directories)
    return ([f"check {package}" for package in every_package]
            + [f"check-tests {package}" for package in every_package]
            + [f"wasm {package}" for package in wasm])


def musl_tests(paths, pull_request):
    """The musl tests for changes to *paths*, or every one when *paths* is
    None."""
    if paths is None or touches(paths, JOB):
        return list(MUSL_TESTS)
    dependencies = not pull_request and touches(paths, DEPENDENCIES)
    return [test for test, code in MUSL_TESTS.items() if dependencies or touches(paths, code)]


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("base", nargs="?", help="the commit the musl tests' change is compared with")
    parser.add_argument("--pull-request", action="store_true",
                        help="choose the musl tests for a PR rather than a push to main")
    parser.add_argument("--musl-tests", action="store_true",
                        help="print the musl tests rather than the checks")
    arguments = parser.parse_args()
    if not arguments.musl_tests and (arguments.base or arguments.pull_request):
        parser.error("the crate checks cover every package: a base and --pull-request need --musl-tests")
    if arguments.musl_tests:
        chosen = musl_tests(build_changes(arguments.base) if arguments.base else None, arguments.pull_request)
    else:
        metadata = cargo_metadata()
        chosen = crate_checks(Workspace.from_metadata(metadata), wasm_packages(metadata))
    for step in chosen:
        print(step)


if __name__ == "__main__":
    main()
