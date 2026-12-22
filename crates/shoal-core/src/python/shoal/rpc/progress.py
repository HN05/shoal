# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
from __future__ import annotations

from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec, _runtime
from .types import (
    NewStep,
    ProgressAddBlockerResult,
    ProgressRemoveBlockerResult,
    ProgressSetStatusResult,
    ProgressSetStepsResult,
    ProgressShowResult,
    SpaceSelector,
    StepNumber,
)


def show(
    *,
    space: Optional[SpaceSelector] = None,
) -> ProgressShowResult:
    """Read a space's progress: its status line, steps and blockers; the
    space `space`, else the caller's own."""
    return _runtime.call(
        "shoal/progress/show",
        [
            ("space", Optional[SpaceSelector], space),
        ],
        ProgressShowResult,
    )


def set_status(
    *,
    space: Optional[SpaceSelector] = None,
    status: Optional[str] = None,
) -> ProgressSetStatusResult:
    """Set a space's status line, one line in the agent's words, or clear it
    without `status`; the space `space`, else the caller's own."""
    return _runtime.call(
        "shoal/progress/set_status",
        [
            ("space", Optional[SpaceSelector], space),
            ("status", Optional[str], status),
        ],
        ProgressSetStatusResult,
        write=True,
    )


def set_steps(
    steps: List[NewStep],
    *,
    space: Optional[SpaceSelector] = None,
) -> ProgressSetStepsResult:
    """Replace a space's plan with `steps`, in order; the space `space`, else
    the caller's own."""
    return _runtime.call(
        "shoal/progress/set_steps",
        [
            ("steps", List[NewStep], steps),
            ("space", Optional[SpaceSelector], space),
        ],
        ProgressSetStepsResult,
        write=True,
    )


def add_blocker(
    blocker: str,
    *,
    reason: str,
    space: Optional[SpaceSelector] = None,
    step: Optional[StepNumber] = None,
) -> ProgressAddBlockerResult:
    """Record what blocks a space, or one of its steps with `step`: an issue,
    PR or CI run by its selector or URL, or a space by its selector, with a
    one-line `reason`. The space `space`, else the caller's own."""
    return _runtime.call(
        "shoal/progress/add_blocker",
        [
            ("blocker", str, blocker),
            ("reason", str, reason),
            ("space", Optional[SpaceSelector], space),
            ("step", Optional[StepNumber], step),
        ],
        ProgressAddBlockerResult,
        write=True,
    )


def remove_blocker(
    blocker: str,
    *,
    space: Optional[SpaceSelector] = None,
    step: Optional[StepNumber] = None,
) -> ProgressRemoveBlockerResult:
    """Remove a blocker of a space, or of one of its steps with `step`; the
    space `space`, else the caller's own."""
    return _runtime.call(
        "shoal/progress/remove_blocker",
        [
            ("blocker", str, blocker),
            ("space", Optional[SpaceSelector], space),
            ("step", Optional[StepNumber], step),
        ],
        ProgressRemoveBlockerResult,
        write=True,
    )
