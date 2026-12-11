"""Print the command line each call of the package runs, without running it,
for shoal-cli's test that reads them with the CLI's own parser.

The first argument is a JSON list of calls, each a function's dotted path
below the package, its positional arguments and its keyword arguments. It
prints a JSON list of each call's arguments after the executable.
"""
import functools
import json
import sys
import types
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import shoal  # noqa: E402
from shoal import _runtime  # noqa: E402


class _Ran(Exception):
    def __init__(self, argv):
        super().__init__()
        self.argv = argv


def _run(argv, **_):
    raise _Ran(argv)


_runtime.subprocess = types.SimpleNamespace(run=_run, DEVNULL=None, PIPE=None)


def argv_of(path, args, kwargs):
    function = functools.reduce(getattr, path.split("."), shoal)
    try:
        function(*args, **kwargs)
    except _Ran as ran:
        return ran.argv[1:]
    raise AssertionError(f"{path} ran nothing")


if __name__ == "__main__":
    calls = json.loads(sys.argv[1])
    print(json.dumps([argv_of(*call) for call in calls]))
