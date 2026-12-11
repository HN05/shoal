# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Optional, Union
from ._runtime import PathArg, Text
from . import _runtime
from .types import Fired, TriggerStatus


def ls(
    *,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[TriggerStatus]:
    return _runtime.call("trigger ls", [_runtime.value("--repo", repo)], stdin=stdin)


def pause(
    name: Text,
    *,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> TriggerStatus:
    return _runtime.call(
        "trigger pause",
        [_runtime.value("--repo", repo)],
        [name],
        stdin=stdin,
    )


def resume(
    name: Text,
    *,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> TriggerStatus:
    return _runtime.call(
        "trigger resume",
        [_runtime.value("--repo", repo)],
        [name],
        stdin=stdin,
    )


def run(
    name: Text,
    *,
    repo: Optional[Text] = None,
    payload: Optional[PathArg] = None,
    header: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Fired]:
    return _runtime.call(
        "trigger run",
        [
            _runtime.value("--repo", repo),
            _runtime.value("--payload", payload),
            _runtime.value("--header", header),
        ],
        [name],
        stdin=stdin,
    )
