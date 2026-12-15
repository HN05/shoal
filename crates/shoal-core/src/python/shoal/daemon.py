# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Literal, Optional, Union
from ._runtime import PathArg, Text
from . import _runtime
from .types import DaemonExit, DaemonInstall, DaemonStart, Dumped, SlowUnit


def dump(
    *,
    since: Optional[Text] = None,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    class_: Optional[Literal["state", "journal", "edit", "usage"]] = None,
    records: bool = False,
    database: Optional[PathArg] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Dumped]:
    return _runtime.call(
        "daemon dump",
        [
            _runtime.value("--since", since),
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--class", class_),
            _runtime.switch("--records", records),
            _runtime.value("--database", database),
        ],
        stdin=stdin,
    )


def install(
    *,
    dry_run: bool = False,
    executable: Optional[PathArg] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> DaemonInstall:
    return _runtime.call(
        "daemon install",
        [_runtime.switch("--dry-run", dry_run), _runtime.value("--executable", executable)],
        stdin=stdin,
    )


def restart(
    *,
    no_wait: bool = False,
    force: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> DaemonExit:
    return _runtime.call(
        "daemon restart",
        [_runtime.switch("--no-wait", no_wait), _runtime.switch("--force", force)],
        stdin=stdin,
    )


def slow(
    *,
    since: Optional[Text] = None,
    machine: Optional[Union[bool, Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[SlowUnit]:
    return _runtime.call(
        "daemon slow",
        [_runtime.value("--since", since), _runtime.optional_value("--machine", machine)],
        stdin=stdin,
    )


def start(*, stdin: Optional[Union[str, bytes]] = None) -> DaemonStart:
    return _runtime.call("daemon start", [], stdin=stdin)


def stop(
    *,
    no_wait: bool = False,
    force: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> DaemonExit:
    return _runtime.call(
        "daemon stop",
        [_runtime.switch("--no-wait", no_wait), _runtime.switch("--force", force)],
        stdin=stdin,
    )
