"""Runs the steps of ci.yml's rust job, which `shoal run rust` runs in full
to attest the check: the toolchain check, format, Clippy, the affected tests,
the package source check and the doc tests.

Usage: ci_rust.py [STEP] [--base COMMIT]

Without STEP, it runs every step in order, up to the first that fails. The
change is the commits since HEAD's merge base with COMMIT, origin/main by
default. An empty COMMIT, as a push to main gives, checks every package."""
import argparse
import os
import subprocess
import sys
from dataclasses import dataclass, field
from functools import cached_property
from pathlib import Path

from affected_packages import ALL, Workspace, build_changes, cargo_metadata, doctested, modules_by_crate

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_BASE = "origin/main"


@dataclass(frozen=True)
class Run:
    argv: list
    env: dict = field(default_factory=dict)


class Change:
    """What the commits since *base* change. An empty *base* changes every
    package."""

    def __init__(self, base):
        self.base = base

    @cached_property
    def paths(self):
        """The changed paths, or None where every package counts as changed."""
        if not self.base:
            return None
        paths = build_changes(self.base)
        if paths is None:
            print(f"no merge base with {self.base}: every package is affected")
        return paths

    @cached_property
    def workspace(self):
        return Workspace.from_metadata(self.metadata)

    @cached_property
    def metadata(self):
        return cargo_metadata()

    @cached_property
    def packages(self):
        """ALL, or the names of the affected packages."""
        return ALL if self.paths is None else self.workspace.affected(self.paths)

    @cached_property
    def tests(self):
        """ALL, or the nextest filterset of the affected tests."""
        if self.paths is None:
            return ALL
        return self.workspace.nextest_filter(self.paths, modules_by_crate(ROOT))

    @cached_property
    def doctested(self):
        """Whether an affected package holds a doc test."""
        if self.packages == ALL:
            return True
        return bool(doctested(self.workspace, self.packages, Path(self.metadata["workspace_root"])))


# Each step gives the command it runs, or why it runs none.
def toolchain(change):
    return Run([".forgejo/scripts/check-toolchain.sh"])


def fmt(change):
    return Run(["cargo", "fmt", "--all", "--", "--check"])


def clippy(change):
    # The whole workspace builds: with `-p`, Cargo would unify features over
    # the selected packages alone and rebuild dependencies the seed has.
    return affected(change) or Run(["cargo", "clippy", "--locked", "--all-targets"],
                                   {"CARGO_BUILD_WARNINGS": "deny"})


def nextest(change):
    skipped = affected(change)
    if skipped:
        return skipped
    print(f"tests: {change.tests}")
    if not change.tests:
        return "no affected package holds a test"
    selection = [] if change.tests == ALL else ["--no-tests=pass", "-E", change.tests]
    archive = os.environ.get("SHOAL_TEST_REX_ARCHIVE") or "download"
    return Run(["cargo", "nextest", "run", "--locked", "--profile", "ci", *selection],
               {"SHOAL_TEST_REX_ARCHIVE": archive})


def package_sources(change):
    return affected(change) or Run([sys.executable, "scripts/check_package_sources.py"])


def doctests(change):
    skipped = affected(change)
    if skipped:
        return skipped
    if not change.doctested:
        return "no affected package holds a doc test"
    # Only doc tests have `(line ` in their names, so the test binaries
    # nextest built run nothing.
    return Run(["cargo", "test", "--locked", "--", "(line "])


def affected(change):
    """Why a step that checks the affected packages runs nothing, or None."""
    packages = change.packages
    print(f"affected packages: {ALL if packages == ALL else ' '.join(packages) or 'none'}")
    return None if packages else "no package is affected"


STEPS = {
    "toolchain": toolchain,
    "fmt": fmt,
    "clippy": clippy,
    "nextest": nextest,
    "package-sources": package_sources,
    "doctests": doctests,
}


def run_step(name, change):
    """The exit status of the step *name*."""
    planned = STEPS[name](change)
    if isinstance(planned, str):
        print(f"{name}: {planned}")
        return 0
    return subprocess.run(planned.argv, cwd=ROOT, env={**os.environ, **planned.env}).returncode


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("step", nargs="?", choices=list(STEPS), help="the one step to run")
    parser.add_argument("--base", default=DEFAULT_BASE,
                        help="the commit the change is compared with; empty for every package")
    arguments = parser.parse_args()
    os.chdir(ROOT)
    # Each line before the output of the commands it starts.
    sys.stdout.reconfigure(line_buffering=True)
    change = Change(arguments.base)
    for name in [arguments.step] if arguments.step else STEPS:
        print(f"==> {name}")
        status = run_step(name, change)
        if status:
            return status
    return 0


if __name__ == "__main__":
    sys.exit(main())
