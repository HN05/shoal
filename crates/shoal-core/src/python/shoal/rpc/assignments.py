# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
from __future__ import annotations

from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec, _runtime
from .types import (
    Completion,
    NewFile,
    SpaceSelector,
)


def done(
    *,
    attach: Optional[List[NewFile]] = None,
    cleanup: Optional[bool] = None,
    integrated: Optional[bool] = None,
    keep_demos: Optional[bool] = None,
    space: Optional[SpaceSelector] = None,
    summary: Optional[str] = None,
) -> Completion:
    """Record that a space's work is finished at its HEAD, which tells its
    coordinator and closes its threads; the space `space`, else the
    caller's own. Files a relative path names from the client's working
    directory hand back what is longer than `summary`."""
    return _runtime.call(
        "shoal/assignments/done",
        [
            ("attach", Optional[List[NewFile]], attach),
            ("cleanup", Optional[bool], cleanup),
            ("integrated", Optional[bool], integrated),
            ("keep_demos", Optional[bool], keep_demos),
            ("space", Optional[SpaceSelector], space),
            ("summary", Optional[str], summary),
        ],
        Completion,
        write=True,
    )


def undo_done(
    *,
    space: Optional[SpaceSelector] = None,
) -> Completion:
    """Withdraw a space's recorded completion and reopen the threads it
    closed; the space `space`, else the caller's own."""
    return _runtime.call(
        "shoal/assignments/undo_done",
        [
            ("space", Optional[SpaceSelector], space),
        ],
        Completion,
        write=True,
    )
