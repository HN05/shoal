# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Optional, Union
from ._runtime import Text
from . import _runtime
from .types import WorktreeGoes


def rm(
    worktree: Optional[Text] = None,
    *,
    stdin: Optional[Union[str, bytes]] = None,
) -> WorktreeGoes:
    return _runtime.call("worktree rm", [], [worktree], stdin=stdin)
