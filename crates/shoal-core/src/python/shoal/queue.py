# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Optional, Union
from ._runtime import Text
from . import _runtime
from .types import Cancelled, Queue, Started3


def __call__(*, repo: Optional[Text] = None, print: bool = False) -> Queue:
    return _runtime.call(
        "queue",
        [_runtime.value("--repo", repo), _runtime.switch("--print", print)],
    )


def cancel(entry: Optional[Text] = None) -> Cancelled:
    return _runtime.call("queue cancel", [], [entry])


def start(
    entry: Optional[Text] = None,
    *,
    attach: bool = False,
    machine: Optional[Union[bool, Text]] = None,
) -> Started3:
    return _runtime.call(
        "queue start",
        [_runtime.switch("--attach", attach), _runtime.optional_value("--machine", machine)],
        [entry],
    )


_runtime.callable_module(__name__)
