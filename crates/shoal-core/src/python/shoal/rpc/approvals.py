# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
from __future__ import annotations

from typing import Any, Callable, Dict, List, Literal, Optional, Tuple, Union

from . import _codec, _runtime
from .types import (
    ApprovalRequest,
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
