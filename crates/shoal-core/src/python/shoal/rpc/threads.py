# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
from __future__ import annotations

from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec, _runtime
from .types import (
    Answer,
    Edit2,
    EditSelector,
    FindingSeverity,
    Listing,
    NewCodeRef,
    NewFile,
    Offer,
    Outcome,
    SpaceSelector,
    Thread,
    ThreadKind,
    ThreadSelector,
    ThreadState,
    ThreadsCurrentResult,
    ThreadsSwitchResult,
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
    attach: Optional[List[NewFile]] = None,
    code: Optional[List[NewCodeRef]] = None,
    edits: Optional[List[EditSelector]] = None,
    from_: Optional[SpaceSelector] = None,
    offer: Optional[Offer] = None,
) -> Thread:
    """Post in a thread: text, and optionally the code, edits and files it
    points at, a surface for the other side to answer, or an answer to the
    other side's latest surface."""
    return _runtime.call(
        "shoal/threads/post",
        [
            ("thread", ThreadSelector, thread),
            ("text", str, text),
            ("answer", Optional[Answer], answer),
            ("attach", Optional[List[NewFile]], attach),
            ("code", Optional[List[NewCodeRef]], code),
            ("edits", Optional[List[EditSelector]], edits),
            ("from", Optional[SpaceSelector], from_),
            ("offer", Optional[Offer], offer),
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


def reopen(
    thread: ThreadSelector,
    *,
    from_: Optional[SpaceSelector] = None,
) -> Thread:
    """Reopen a thread the caller resolved."""
    return _runtime.call(
        "shoal/threads/reopen",
        [
            ("thread", ThreadSelector, thread),
            ("from", Optional[SpaceSelector], from_),
        ],
        Thread,
        write=True,
    )


def forward(
    thread: ThreadSelector,
    *,
    from_: Optional[SpaceSelector] = None,
    note: Optional[str] = None,
    to: Optional[SpaceSelector] = None,
    unlink: Optional[bool] = None,
) -> Thread:
    """Hand the caller's role in a thread, its opener's or holder's, to the
    space `to`, else to the caller's coordinator. The caller stays linked
    to the thread unless `unlink`."""
    return _runtime.call(
        "shoal/threads/forward",
        [
            ("thread", ThreadSelector, thread),
            ("from", Optional[SpaceSelector], from_),
            ("note", Optional[str], note),
            ("to", Optional[SpaceSelector], to),
            ("unlink", Optional[bool], unlink),
        ],
        Thread,
        write=True,
    )


def invite(
    thread: ThreadSelector,
    *,
    spaces: List[SpaceSelector],
    from_: Optional[SpaceSelector] = None,
    note: Optional[str] = None,
) -> Thread:
    """Bring spaces into a thread as participants, space 0 for the user, who
    read it and hear its posts from then on."""
    return _runtime.call(
        "shoal/threads/invite",
        [
            ("thread", ThreadSelector, thread),
            ("spaces", List[SpaceSelector], spaces),
            ("from", Optional[SpaceSelector], from_),
            ("note", Optional[str], note),
        ],
        Thread,
        write=True,
    )


def link(
    thread: ThreadSelector,
    *,
    space: Optional[SpaceSelector] = None,
) -> Thread:
    """Link a thread to a space as related, so the space's agent hears its new
    posts: the space `space`, else the caller's own."""
    return _runtime.call(
        "shoal/threads/link",
        [
            ("thread", ThreadSelector, thread),
            ("space", Optional[SpaceSelector], space),
        ],
        Thread,
        write=True,
    )


def unlink(
    thread: ThreadSelector,
    *,
    space: Optional[SpaceSelector] = None,
) -> Thread:
    """Unlink a thread that a space links as related: the space `space`, else
    the caller's own."""
    return _runtime.call(
        "shoal/threads/unlink",
        [
            ("thread", ThreadSelector, thread),
            ("space", Optional[SpaceSelector], space),
        ],
        Thread,
        write=True,
    )


def switch(
    *,
    space: Optional[SpaceSelector] = None,
    thread: Optional[ThreadSelector] = None,
) -> ThreadsSwitchResult:
    """Make the edits of a space's agent from now on for a thread, or for none
    without `thread`: the space `space`, else the caller's own. The thread
    they are for then."""
    return _runtime.call(
        "shoal/threads/switch",
        [
            ("space", Optional[SpaceSelector], space),
            ("thread", Optional[ThreadSelector], thread),
        ],
        ThreadsSwitchResult,
        write=True,
    )


def current(
    *,
    space: Optional[SpaceSelector] = None,
) -> ThreadsCurrentResult:
    """The thread the edits of a space's agent are for, if any: the space
    `space`, else the caller's own."""
    return _runtime.call(
        "shoal/threads/current",
        [
            ("space", Optional[SpaceSelector], space),
        ],
        ThreadsCurrentResult,
    )


def add_edits(
    thread: ThreadSelector,
    *,
    edits: List[EditSelector],
    space: Optional[SpaceSelector] = None,
) -> List[Edit2]:
    """Put edits into a thread, out of any other. A bare number names an edit
    of the space `space`, else of the caller's own."""
    return _runtime.call(
        "shoal/threads/add_edits",
        [
            ("thread", ThreadSelector, thread),
            ("edits", List[EditSelector], edits),
            ("space", Optional[SpaceSelector], space),
        ],
        List[Edit2],
        write=True,
    )


def remove_edits(
    thread: ThreadSelector,
    *,
    edits: List[EditSelector],
    space: Optional[SpaceSelector] = None,
) -> List[Edit2]:
    """Take edits out of a thread. A bare number names an edit of the space
    `space`, else of the caller's own."""
    return _runtime.call(
        "shoal/threads/remove_edits",
        [
            ("thread", ThreadSelector, thread),
            ("edits", List[EditSelector], edits),
            ("space", Optional[SpaceSelector], space),
        ],
        List[Edit2],
        write=True,
    )
