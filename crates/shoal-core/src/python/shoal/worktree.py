# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Optional, Union
from ._runtime import PathArg, Text
from . import _runtime
from .types import Space, WorktreeGoes


def add(
    branch: Optional[Text] = None,
    *,
    issue: Optional[Text] = None,
    base: Optional[Text] = None,
    at: Optional[Text] = None,
    copy: Optional[Union[bool, Text]] = None,
    checkpoint: Optional[Text] = None,
    adopt: Optional[PathArg] = None,
    path: Optional[PathArg] = None,
    git_profile: Optional[Text] = None,
    skip_setup: bool = False,
    yes: bool = False,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Space:
    return _runtime.call(
        "worktree add",
        [
            _runtime.value("--issue", issue),
            _runtime.value("--base", base),
            _runtime.value("--at", at),
            _runtime.optional_value("--copy", copy),
            _runtime.value("--checkpoint", checkpoint),
            _runtime.value("--adopt", adopt),
            _runtime.value("--path", path),
            _runtime.value("--git-profile", git_profile),
            _runtime.switch("--skip-setup", skip_setup),
            _runtime.switch("--yes", yes),
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
        ],
        [branch],
        stdin=stdin,
    )


def rm(
    worktree: Optional[Text] = None,
    *,
    stdin: Optional[Union[str, bytes]] = None,
) -> WorktreeGoes:
    return _runtime.call("worktree rm", [], [worktree], stdin=stdin)
