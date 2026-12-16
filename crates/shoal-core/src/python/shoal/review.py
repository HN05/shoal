# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Optional, Union
from ._runtime import PathArg, Text
from . import _runtime
from .types import Review


def cancel(
    review: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Review:
    return _runtime.call(
        "review cancel",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [review],
        stdin=stdin,
    )


def ls(
    space: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Review]:
    return _runtime.call(
        "review ls",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--repo", repo),
        ],
        [space],
        stdin=stdin,
    )


def publish(
    review: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    no_sync: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Review]:
    return _runtime.call(
        "review publish",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--no-sync", no_sync),
        ],
        [review],
        stdin=stdin,
    )


def request(
    target: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    repo: Optional[Text] = None,
    agent: Optional[Text] = None,
    model: Optional[Text] = None,
    effort: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Review:
    return _runtime.call(
        "review request",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--repo", repo),
            _runtime.value("--agent", agent),
            _runtime.value("--model", model),
            _runtime.value("--effort", effort),
        ],
        [target],
        stdin=stdin,
    )


def submit(
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    approve: bool = False,
    body: Optional[Text] = None,
    body_file: Optional[PathArg] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Review:
    return _runtime.call(
        "review submit",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--approve", approve),
            _runtime.value("--body", body),
            _runtime.value("--body-file", body_file),
        ],
        stdin=stdin,
    )


def vouch(
    review: Text,
    *,
    undo: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Review:
    return _runtime.call(
        "review vouch",
        [_runtime.switch("--undo", undo)],
        [review],
        stdin=stdin,
    )
