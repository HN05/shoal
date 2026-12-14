# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Optional, Union
from .._runtime import Text
from .. import _runtime
from ..types import DeletedBranch, ListedBranch, Space
from . import base


def create(
    workspace: Optional[Text] = None,
    branch: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    head: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Space:
    return _runtime.call(
        "branch create",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--head", head),
        ],
        [workspace, branch],
        separated=False,
        missing=True,
        stdin=stdin,
    )


def delete(
    *branches: Text,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    repo: Optional[Text] = None,
    merged: bool = False,
    yes: bool = False,
    force: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[DeletedBranch]:
    return _runtime.call(
        "branch delete",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--repo", repo),
            _runtime.switch("--merged", merged),
            _runtime.switch("--yes", yes),
            _runtime.switch("--force", force),
        ],
        [*branches],
        stdin=stdin,
    )


def ls(
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    repo: Optional[Text] = None,
    merged: bool = False,
    unmerged: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[ListedBranch]:
    return _runtime.call(
        "branch ls",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--repo", repo),
            _runtime.switch("--merged", merged),
            _runtime.switch("--unmerged", unmerged),
        ],
        stdin=stdin,
    )


def rename(
    branch: Text,
    *,
    workspace: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Space:
    return _runtime.call(
        "branch rename",
        [_runtime.value("--pr", pr), _runtime.value("--issue", issue)],
        [workspace, branch],
        separated=False,
        missing=True,
        stdin=stdin,
    )
