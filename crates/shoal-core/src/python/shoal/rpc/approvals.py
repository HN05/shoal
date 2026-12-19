# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
from __future__ import annotations

from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec, _runtime
from .types import (
    ApprovalRequest,
    ApprovalSelector,
    Duplicate,
    LabelColor,
    SpaceSelector,
)


def list(
    *,
    space: Optional[SpaceSelector] = None,
) -> List[ApprovalRequest]:
    """List the pending approval requests the caller decides, or those of a
    space."""
    return _runtime.call(
        "shoal/approvals/list",
        [
            ("space", Optional[SpaceSelector], space),
        ],
        List[ApprovalRequest],
    )


def show(
    request: ApprovalSelector,
) -> ApprovalRequest:
    """Read an approval request."""
    return _runtime.call(
        "shoal/approvals/show",
        [
            ("request", ApprovalSelector, request),
        ],
        ApprovalRequest,
    )


def approve(
    request: ApprovalSelector,
    *,
    body: Optional[str] = None,
    color: Optional[LabelColor] = None,
    description: Optional[str] = None,
    name: Optional[str] = None,
    title: Optional[str] = None,
) -> ApprovalRequest:
    """Approve a pending request the caller decides. A proposal opens with
    `title` and `body` in place of its own, and a label proposal with
    `name`, `color` and `description`; an approved command runs with
    the client's environment, without secrets. An approved push answers
    once it ran, with the request as its end decided it."""
    return _runtime.call(
        "shoal/approvals/approve",
        [
            ("request", ApprovalSelector, request),
            ("body", Optional[str], body),
            ("color", Optional[LabelColor], color),
            ("description", Optional[str], description),
            ("name", Optional[str], name),
            ("title", Optional[str], title),
        ],
        ApprovalRequest,
        write=True,
    )


def deny(
    request: ApprovalSelector,
    *,
    duplicate_of: Optional[Duplicate] = None,
    reason: Optional[str] = None,
) -> ApprovalRequest:
    """Deny a pending request the caller decides, with `reason`, or as a
    duplicate of an issue or another request."""
    return _runtime.call(
        "shoal/approvals/deny",
        [
            ("request", ApprovalSelector, request),
            ("duplicate_of", Optional[Duplicate], duplicate_of),
            ("reason", Optional[str], reason),
        ],
        ApprovalRequest,
        write=True,
    )


def escalate(
    request: ApprovalSelector,
    *,
    space: Optional[SpaceSelector] = None,
) -> ApprovalRequest:
    """Pass a request the caller would decide to the next party above that may
    decide it, as the space `space`, else the caller's own."""
    return _runtime.call(
        "shoal/approvals/escalate",
        [
            ("request", ApprovalSelector, request),
            ("space", Optional[SpaceSelector], space),
        ],
        ApprovalRequest,
        write=True,
    )


def withdraw(
    request: ApprovalSelector,
) -> ApprovalRequest:
    """Withdraw a pending request that the caller's space, or a space below
    it, made."""
    return _runtime.call(
        "shoal/approvals/withdraw",
        [
            ("request", ApprovalSelector, request),
        ],
        ApprovalRequest,
        write=True,
    )
