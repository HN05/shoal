# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Optional, Union
from ._runtime import PathArg, Text
from . import _runtime
from .types import AttachedFile


def __call__(
    space: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    path: bool = False,
    print: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[AttachedFile]:
    return _runtime.call(
        "files",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--path", path),
            _runtime.switch("--print", print),
        ],
        [space],
        stdin=stdin,
    )


def add(
    *files: Text,
    from_: Optional[Text] = None,
    id: Optional[List[int]] = None,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[AttachedFile]:
    return _runtime.call(
        "files add",
        [
            _runtime.value("--from", from_),
            _runtime.value("--id", id),
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [*files],
        stdin=stdin,
    )


def cp(
    space: Text,
    *files: Text,
    id: Optional[List[int]] = None,
    dir: Optional[PathArg] = None,
    force: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[str]:
    return _runtime.call(
        "files cp",
        [
            _runtime.value("--id", id),
            _runtime.value("--dir", dir),
            _runtime.switch("--force", force),
        ],
        [space, *files],
        stdin=stdin,
    )


def rm(
    *files: Text,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    yes: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[AttachedFile]:
    return _runtime.call(
        "files rm",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--all", all),
            _runtime.switch("--yes", yes),
        ],
        [*files],
        stdin=stdin,
    )


_runtime.callable_module(__name__)
