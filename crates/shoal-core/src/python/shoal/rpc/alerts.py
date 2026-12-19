# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
from __future__ import annotations

from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec, _runtime
from .types import (
    Alert,
    AlertsOf,
    Cleared,
    NewFile,
    Recipients,
    Sent,
    SpaceSelector,
)


def list(
    *,
    keep_unread: Optional[bool] = None,
    limit: Optional[int] = None,
    of: Optional[AlertsOf] = None,
    unread: Optional[bool] = None,
) -> List[Alert]:
    """List alerts, oldest first: those `of` names, else the caller's own
    space's, or the user's for a caller without one. A listing of one
    party's alerts marks those it shows read, unless `keep_unread`."""
    return _runtime.call(
        "shoal/alerts/list",
        [
            ("keep_unread", Optional[bool], keep_unread),
            ("limit", Optional[int], limit),
            ("of", Optional[AlertsOf], of),
            ("unread", Optional[bool], unread),
        ],
        List[Alert],
        write=True,
    )


def send(
    *,
    text: str,
    attach: Optional[List[NewFile]] = None,
    from_: Optional[SpaceSelector] = None,
    to: Optional[Recipients] = None,
    wake: Optional[bool] = None,
) -> Sent:
    """Send an alert: a one-way notice, with files attached by path, which a
    relative path names from the client's working directory."""
    return _runtime.call(
        "shoal/alerts/send",
        [
            ("text", str, text),
            ("attach", Optional[List[NewFile]], attach),
            ("from", Optional[SpaceSelector], from_),
            ("to", Optional[Recipients], to),
            ("wake", Optional[bool], wake),
        ],
        Sent,
        write=True,
    )


def clear(
) -> Cleared:
    """Clear the user's alerts."""
    return _runtime.call(
        "shoal/alerts/clear",
        [
        ],
        Cleared,
        write=True,
    )


def withdraw(
    alert: _codec.Wide,
    *,
    from_: Optional[SpaceSelector] = None,
    space: Optional[SpaceSelector] = None,
) -> Alert:
    """Withdraw an alert the caller sent, until its recipient reads it. The
    space it went to finds it on that space's machine."""
    return _runtime.call(
        "shoal/alerts/withdraw",
        [
            ("alert", _codec.Wide, alert),
            ("from", Optional[SpaceSelector], from_),
            ("space", Optional[SpaceSelector], space),
        ],
        Alert,
        write=True,
    )
