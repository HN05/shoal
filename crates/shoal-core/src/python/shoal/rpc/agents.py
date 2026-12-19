# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
from __future__ import annotations

from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec, _runtime
from .types import (
    Expected,
    InterruptedTurns,
    RunningAgent,
    SpaceSelector,
)


def list(
) -> List[RunningAgent]:
    """List the agents running on this machine in the spaces the caller reads,
    with the turn state each reported last."""
    return _runtime.call(
        "shoal/agents/list",
        [
        ],
        List[RunningAgent],
    )


def interrupt(
    space: SpaceSelector,
    *,
    expected: Optional[Expected] = None,
) -> InterruptedTurns:
    """Cancel the running turn of a space's agent, which keeps running and
    waits for its next prompt. With `expected`, only while the agent still
    runs that turn for that thread; otherwise fail with `not_found` and leave
    the agent running. Stopping the agent and cancelling a request are other
    operations."""
    return _runtime.call(
        "shoal/agents/interrupt",
        [
            ("space", SpaceSelector, space),
            ("expected", Optional[Expected], expected),
        ],
        InterruptedTurns,
        write=True,
    )
