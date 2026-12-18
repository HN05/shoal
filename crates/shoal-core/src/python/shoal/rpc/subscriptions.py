# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
from __future__ import annotations

from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec, _runtime
from .types import (
    Subscribed,
    SubscriptionUpdate,
    Topic,
)


def subscribe(
    *,
    topics: List[Topic],
    on_update: Callable[[SubscriptionUpdate], None],
) -> Subscribed:
    """Follow the records of `topics`: the reply gives the subscription's ID,
    then `shoal/subscriptions/update` notifications bring a snapshot of
    every record and each change after it, in order. Spaces, their links and
    sessions are those the caller reads; threads, approval requests and
    alerts those of the spaces it controls."""
    return _runtime.call(
        "shoal/subscriptions/subscribe",
        [
            ("topics", List[Topic], topics),
        ],
        Subscribed,
        notification=("shoal/subscriptions/update", SubscriptionUpdate, on_update),
    )


def unsubscribe(
    subscription: str,
) -> None:
    """Stop a subscription. No update for it follows the reply."""
    return _runtime.call(
        "shoal/subscriptions/unsubscribe",
        [
            ("subscription", str, subscription),
        ],
        None,
    )
