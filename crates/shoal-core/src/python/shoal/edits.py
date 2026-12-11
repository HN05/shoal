# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Optional, Union
from ._runtime import Text
from . import _runtime
from .types import Edit2


def __call__(
    *,
    thread: Optional[Text] = None,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Edit2]:
    return _runtime.call(
        "edits",
        [
            _runtime.value("--thread", thread),
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        stdin=stdin,
    )


def claim(
    *edits: Text,
    thread: Optional[Text] = None,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Edit2]:
    return _runtime.call(
        "edits claim",
        [
            _runtime.value("--thread", thread),
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [*edits],
        stdin=stdin,
    )


def unclaim(
    *edits: Text,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Edit2]:
    return _runtime.call(
        "edits unclaim",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [*edits],
        stdin=stdin,
    )


_runtime.callable_module(__name__)
