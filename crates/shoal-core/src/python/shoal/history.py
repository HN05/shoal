# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Optional, Union
from ._runtime import Text
from . import _runtime
from .types import AuditEntry


def sim(
    *,
    workspace: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    limit: Optional[int] = None,
    before: Optional[int] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[AuditEntry]:
    return _runtime.call(
        "history sim",
        [
            _runtime.value("--workspace", workspace),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--all", all),
            _runtime.value("--limit", limit),
            _runtime.value("--before", before),
        ],
        stdin=stdin,
    )
