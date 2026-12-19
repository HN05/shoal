# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
from __future__ import annotations

from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec, _runtime
from .types import (
    Edit2,
    EditDiff,
    EditSelector,
    SpaceSelector,
    ThreadSelector,
)


def list(
    *,
    since: Optional[int] = None,
    space: Optional[SpaceSelector] = None,
    thread: Optional[ThreadSelector] = None,
) -> List[Edit2]:
    """List the edits Shoal attributed in a space's worktree, the latest
    first, with the agent, command or person that made each and the thread
    it was for."""
    return _runtime.call(
        "shoal/edits/list",
        [
            ("since", Optional[int], since),
            ("space", Optional[SpaceSelector], space),
            ("thread", Optional[ThreadSelector], thread),
        ],
        List[Edit2],
    )


def diffs(
    *,
    since: Optional[int] = None,
    space: Optional[SpaceSelector] = None,
    thread: Optional[ThreadSelector] = None,
) -> List[EditDiff]:
    """The edits of a space as `list` filters them, each with the lines it
    removed and added."""
    return _runtime.call(
        "shoal/edits/diffs",
        [
            ("since", Optional[int], since),
            ("space", Optional[SpaceSelector], space),
            ("thread", Optional[ThreadSelector], thread),
        ],
        List[EditDiff],
    )


def claim(
    edits: List[EditSelector],
    *,
    space: Optional[SpaceSelector] = None,
    thread: Optional[ThreadSelector] = None,
) -> List[Edit2]:
    """Make edits the caller's own, for the thread `thread` when given. A bare
    number names an edit of the space `space`, else of the caller's own."""
    return _runtime.call(
        "shoal/edits/claim",
        [
            ("edits", List[EditSelector], edits),
            ("space", Optional[SpaceSelector], space),
            ("thread", Optional[ThreadSelector], thread),
        ],
        List[Edit2],
        write=True,
    )


def unclaim(
    edits: List[EditSelector],
    *,
    space: Optional[SpaceSelector] = None,
) -> List[Edit2]:
    """Make edits someone else's, for no thread. A bare number names an edit
    of the space `space`, else of the caller's own."""
    return _runtime.call(
        "shoal/edits/unclaim",
        [
            ("edits", List[EditSelector], edits),
            ("space", Optional[SpaceSelector], space),
        ],
        List[Edit2],
        write=True,
    )
