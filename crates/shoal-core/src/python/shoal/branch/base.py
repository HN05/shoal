# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Optional
from .._runtime import Text
from .. import _runtime
from ..types import Bases


def __call__(
    workspace: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
) -> Bases:
    return _runtime.call(
        "branch base",
        [_runtime.value("--pr", pr), _runtime.value("--issue", issue)],
        [workspace],
    )


def clear(
    *,
    workspace: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
) -> Bases:
    return _runtime.call(
        "branch base clear",
        [
            _runtime.value("--workspace", workspace),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
    )


def set(
    base: Optional[Text] = None,
    *,
    workspace: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
) -> Bases:
    return _runtime.call(
        "branch base set",
        [
            _runtime.value("--workspace", workspace),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [base],
    )


_runtime.callable_module(__name__)
