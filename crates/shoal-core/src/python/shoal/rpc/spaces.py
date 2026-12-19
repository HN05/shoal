# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
from __future__ import annotations

from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec, _runtime
from .types import (
    Current,
    Members,
    Query,
    Question,
    Resolved,
    Selector,
    Space,
    SpaceSelector,
    StatusReply,
)


def list(
    *,
    question: Optional[Question] = None,
) -> List[Space]:
    """List the spaces on this machine the caller reads, or with `question`
    `control` those it controls, its own first, workspaces and chats alike."""
    return _runtime.call(
        "shoal/spaces/list",
        [
            ("question", Optional[Question], question),
        ],
        List[Space],
    )


def status(
    space: SpaceSelector,
) -> StatusReply:
    """Inspect a space: its links, agents, leases and assignment, from the
    machine that runs it, or what that machine last reported while it is
    offline."""
    return _runtime.call(
        "shoal/spaces/status",
        [
            ("space", SpaceSelector, space),
        ],
        StatusReply,
    )


def resolve(
    selector: Selector,
    *,
    space: Optional[SpaceSelector] = None,
) -> Resolved:
    """Resolve one selector, such as `s12/t3` or `pr42`, to the entity it names
    that the caller reads."""
    return _runtime.call(
        "shoal/spaces/resolve",
        [
            ("selector", Selector, selector),
            ("space", Optional[SpaceSelector], space),
        ],
        Resolved,
    )


def resolve_set(
    selectors: List[Query],
    *,
    after: Optional[Selector] = None,
    limit: Optional[int] = None,
    space: Optional[SpaceSelector] = None,
) -> Members:
    """Resolve a page of what several selectors name together, such as
    `s12/t:open` and `pr`, each entity once."""
    return _runtime.call(
        "shoal/spaces/resolve_set",
        [
            ("selectors", List[Query], selectors),
            ("after", Optional[Selector], after),
            ("limit", Optional[int], limit),
            ("space", Optional[SpaceSelector], space),
        ],
        Members,
    )


def resolve_current(
    current: Current,
) -> Resolved:
    """Resolve a selector of what the client's working directory is in: `.`
    for its innermost space, `..` for that space's parent, `s.`, `r.` for
    its repository, `m.` for its machine or `pr.` for its PR."""
    return _runtime.call(
        "shoal/spaces/resolve_current",
        [
            ("current", Current, current),
        ],
        Resolved,
    )
