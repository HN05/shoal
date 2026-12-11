# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Literal, Optional
from ._runtime import PathArg, Text
from . import _runtime
from .types import Review


def cancel(
    id: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
) -> Review:
    return _runtime.call(
        "review cancel",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [id],
    )


def ls(
    space: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    repo: Optional[Text] = None,
) -> List[Review]:
    return _runtime.call(
        "review ls",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--repo", repo),
        ],
        [space],
    )


def request(
    target: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    repo: Optional[Text] = None,
    agent: Optional[Literal["codex", "claude", "opencode", "pi", "grok", "happy-claude", "happy-codex"]] = None,
    model: Optional[Text] = None,
    effort: Optional[Text] = None,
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
    )


def submit(
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    approve: bool = False,
    body: Optional[Text] = None,
    body_file: Optional[PathArg] = None,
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
    )


def vouch(id: Text, *, undo: bool = False) -> Review:
    return _runtime.call("review vouch", [_runtime.switch("--undo", undo)], [id])
