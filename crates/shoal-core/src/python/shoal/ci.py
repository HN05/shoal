# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Optional
from ._runtime import Text
from . import _runtime
from .types import CiActOutcome, Run, RunsApproved, StartedRun


def approve(
    run: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
) -> RunsApproved:
    return _runtime.call(
        "ci approve",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
        ],
        [run],
    )


def cancel(
    run: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    check: Optional[List[Text]] = None,
) -> CiActOutcome:
    return _runtime.call(
        "ci cancel",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
            _runtime.value("--check", check),
        ],
        [run],
    )


def ls(
    *,
    space: Optional[Text] = None,
    branch: Optional[Text] = None,
    pr: Optional[Text] = None,
    repo: Optional[Text] = None,
    workflow: Optional[Text] = None,
    limit: Optional[int] = None,
) -> List[Run]:
    return _runtime.call(
        "ci ls",
        [
            _runtime.value("--space", space),
            _runtime.value("--branch", branch),
            _runtime.value("--pr", pr),
            _runtime.value("--repo", repo),
            _runtime.value("--workflow", workflow),
            _runtime.value("--limit", limit),
        ],
    )


def rerun(
    run: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    space: Optional[Text] = None,
    repo: Optional[Text] = None,
    check: Optional[List[Text]] = None,
    failed: bool = False,
) -> CiActOutcome:
    return _runtime.call(
        "ci rerun",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--space", space),
            _runtime.value("--repo", repo),
            _runtime.value("--check", check),
            _runtime.switch("--failed", failed),
        ],
        [run],
    )


def run(
    workflow: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    branch: Optional[Text] = None,
    repo: Optional[Text] = None,
    input: Optional[List[Text]] = None,
) -> StartedRun:
    return _runtime.call(
        "ci run",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--branch", branch),
            _runtime.value("--repo", repo),
            _runtime.value("--input", input),
        ],
        [workflow],
    )
