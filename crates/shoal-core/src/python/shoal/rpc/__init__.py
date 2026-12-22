# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
"""Shoal's public API over JSON-RPC: a function for each method, which
sends its request through the caller's `shoal rpc` session, or the function
a runtime passes to `install`."""
from __future__ import annotations

from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec, _runtime
from .types import (
    Initialized,
)
from ._runtime import ResponseError, install
from ._session import REQUEST_CANCELLED, Call, Disconnected, Session, Updates, follow, start
from .errors import RpcError
from . import agents, alerts, approvals, assignments, edits, errors, events, progress, sleep, spaces, subscriptions, threads, types

PROTOCOL = "0.18"
"""The public protocol these bindings speak, which `initialize` names."""


def initialize(
    *,
    client: str,
    protocol: str,
) -> Initialized:
    """Agree on the public protocol before any other request. A protocol other
    than the server's fails with `protocol_mismatch`, naming both."""
    return _runtime.call(
        "shoal/initialize",
        [
            ("client", str, client),
            ("protocol", str, protocol),
        ],
        Initialized,
    )
