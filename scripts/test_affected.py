"""Runs the tests a branch's commits can affect, as CI selects them.

Usage: test_affected.py [BASE] [NEXTEST ARGUMENTS...]

BASE, the commit the branch is compared with, defaults to origin/main. The
filterset is the one `scripts/affected_packages.py --nextest-filter` prints;
the remaining arguments go to `cargo nextest run`, which keeps its programs
apart from other builds' (scripts/private_outputs.py)."""
import subprocess
import sys
from pathlib import Path

from affected_packages import ALL
from private_outputs import NoOutputs, private_outputs

DEFAULT_BASE = "origin/main"
AFFECTED_PACKAGES = Path(__file__).with_name("affected_packages.py")


def split_arguments(arguments):
    """A first argument that is not an option names the base."""
    if arguments and not arguments[0].startswith("-"):
        return arguments[0], arguments[1:]
    return DEFAULT_BASE, arguments


def nextest_command(selection, arguments):
    """The nextest run for the filterset *selection*."""
    if selection == ALL:
        return ["cargo", "nextest", "run", *arguments]
    return ["cargo", "nextest", "run", "-E", selection, *arguments]


def affected_tests(base):
    return subprocess.run([sys.executable, str(AFFECTED_PACKAGES), "--nextest-filter", base],
                          check=True, stdout=subprocess.PIPE, text=True).stdout.strip()


def main():
    base, arguments = split_arguments(sys.argv[1:])
    selection = affected_tests(base)
    if not selection:
        print(f"no test is affected by the commits since {base}")
        return 0
    try:
        with private_outputs(arguments) as outputs:
            return subprocess.run(nextest_command(selection, outputs.arguments),
                                  pass_fds=[outputs.lock]).returncode
    except NoOutputs as reason:
        print(reason, file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
