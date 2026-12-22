# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
from __future__ import annotations

from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec, _runtime
from .types import (
    SleepMode,
    Slept,
    SpaceSelector,
)


def set(
    mode: SleepMode,
    *,
    space: Optional[SpaceSelector] = None,
) -> Slept:
    """Put a space's agent to sleep, or wake it; the space `space`, else the
    caller's own."""
    return _runtime.call(
        "shoal/sleep/set",
        [
            ("mode", SleepMode, mode),
            ("space", Optional[SpaceSelector], space),
        ],
        Slept,
        write=True,
    )
