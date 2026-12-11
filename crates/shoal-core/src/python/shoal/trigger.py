# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Optional
from ._runtime import PathArg, Text
from . import _runtime
from .types import Fired, TriggerStatus


def ls(*, repo: Optional[Text] = None) -> List[TriggerStatus]:
    return _runtime.call("trigger ls", [_runtime.value("--repo", repo)])


def pause(name: Text, *, repo: Optional[Text] = None) -> TriggerStatus:
    return _runtime.call("trigger pause", [_runtime.value("--repo", repo)], [name])


def resume(name: Text, *, repo: Optional[Text] = None) -> TriggerStatus:
    return _runtime.call("trigger resume", [_runtime.value("--repo", repo)], [name])


def run(
    name: Text,
    *,
    repo: Optional[Text] = None,
    payload: Optional[PathArg] = None,
    header: Optional[List[Text]] = None,
) -> List[Fired]:
    return _runtime.call(
        "trigger run",
        [
            _runtime.value("--repo", repo),
            _runtime.value("--payload", payload),
            _runtime.value("--header", header),
        ],
        [name],
    )
