# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
from __future__ import annotations

from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec, _runtime
from .types import (
    Answer,
    FindingSeverity,
    Listing,
    NewCodeRef,
    Outcome,
    SpaceSelector,
    Surface,
    Thread,
    ThreadKind,
    ThreadSelector,
    ThreadState,
)


def list(
    *,
    space: Optional[SpaceSelector] = None,
    state: Optional[ThreadState] = None,
) -> Listing:
    """List the threads of a space, else those of the spaces the caller
    controls."""
    return _runtime.call(
        "shoal/threads/list",
        [
            ("space", Optional[SpaceSelector], space),
            ("state", Optional[ThreadState], state),
        ],
        Listing,
    )


def inbox(
) -> Listing:
    """Read the inbox: the open threads that wait for the user."""
    return _runtime.call(
        "shoal/threads/inbox",
        [
        ],
        Listing,
    )


def show(
    thread: ThreadSelector,
) -> Thread:
    """Read a thread with its posts and the edits made for it."""
    return _runtime.call(
        "shoal/threads/show",
        [
            ("thread", ThreadSelector, thread),
        ],
        Thread,
    )


def open(
    *,
    name: str,
    body: Optional[str] = None,
    code: Optional[List[NewCodeRef]] = None,
    from_: Optional[SpaceSelector] = None,
    kind: Optional[ThreadKind] = None,
    severity: Optional[FindingSeverity] = None,
    to: Optional[SpaceSelector] = None,
) -> Thread:
    """Open a thread with the space `to`, else with the caller's coordinator,
    such as a request on code with `kind` `request` and `code`."""
    return _runtime.call(
        "shoal/threads/open",
        [
            ("name", str, name),
            ("body", Optional[str], body),
            ("code", Optional[List[NewCodeRef]], code),
            ("from", Optional[SpaceSelector], from_),
            ("kind", Optional[ThreadKind], kind),
            ("severity", Optional[FindingSeverity], severity),
            ("to", Optional[SpaceSelector], to),
        ],
        Thread,
        write=True,
    )


def post(
    thread: ThreadSelector,
    *,
    text: str,
    answer: Optional[Answer] = None,
    code: Optional[List[NewCodeRef]] = None,
    from_: Optional[SpaceSelector] = None,
    ui: Optional[Surface] = None,
) -> Thread:
    """Post in a thread: text, and optionally the code it points at, a surface
    for the other side to answer, or an answer to the other side's latest
    surface."""
    return _runtime.call(
        "shoal/threads/post",
        [
            ("thread", ThreadSelector, thread),
            ("text", str, text),
            ("answer", Optional[Answer], answer),
            ("code", Optional[List[NewCodeRef]], code),
            ("from", Optional[SpaceSelector], from_),
            ("ui", Optional[Surface], ui),
        ],
        Thread,
        write=True,
    )


def resolve(
    thread: ThreadSelector,
    *,
    outcome: Outcome,
    from_: Optional[SpaceSelector] = None,
    issue: Optional[str] = None,
    of: Optional[ThreadSelector] = None,
    reason: Optional[str] = None,
) -> Thread:
    """Resolve a thread the caller opened, or one it holds as a review finding."""
    return _runtime.call(
        "shoal/threads/resolve",
        [
            ("thread", ThreadSelector, thread),
            ("outcome", Outcome, outcome),
            ("from", Optional[SpaceSelector], from_),
            ("issue", Optional[str], issue),
            ("of", Optional[ThreadSelector], of),
            ("reason", Optional[str], reason),
        ],
        Thread,
        write=True,
    )


def await_post(
    thread: ThreadSelector,
    *,
    after: _codec.Wide,
) -> Thread:
    """Wait until the other side posts after the post `after`, or the thread
    is resolved; the thread then."""
    return _runtime.call(
        "shoal/threads/await_post",
        [
            ("thread", ThreadSelector, thread),
            ("after", _codec.Wide, after),
        ],
        Thread,
    )
