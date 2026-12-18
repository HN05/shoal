# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
from __future__ import annotations

from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec, _runtime
from .types import (
    Edit2,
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
