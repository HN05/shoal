# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Optional, Union
from ._runtime import Text
from . import _runtime
from .types import Cancelled, Queue, Started3


def __call__(
    *,
    machine: Optional[Union[bool, Text]] = None,
    repo: Optional[Text] = None,
    print: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Queue:
    return _runtime.call(
        "queue",
        [
            _runtime.optional_value("--machine", machine),
            _runtime.value("--repo", repo),
            _runtime.switch("--print", print),
        ],
        stdin=stdin,
    )


def cancel(
    entry: Optional[Text] = None,
    *,
    stdin: Optional[Union[str, bytes]] = None,
) -> Cancelled:
    return _runtime.call("queue cancel", [], [entry], stdin=stdin)


def start(
    entry: Optional[Text] = None,
    *,
    attach: bool = False,
    machine: Optional[Union[bool, Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Started3:
    return _runtime.call(
        "queue start",
        [_runtime.switch("--attach", attach), _runtime.optional_value("--machine", machine)],
        [entry],
        stdin=stdin,
    )


_runtime.callable_module(__name__)
