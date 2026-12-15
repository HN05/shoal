# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Optional, Union
from ._runtime import Text
from . import _runtime
from .types import Report


def __call__(
    *,
    dry_run: bool = False,
    repo: Optional[Text] = None,
    yes: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Report:
    return _runtime.call(
        "cleanup",
        [
            _runtime.switch("--dry-run", dry_run),
            _runtime.value("--repo", repo),
            _runtime.switch("--yes", yes),
        ],
        stdin=stdin,
    )


def branches(
    *names: Text,
    dry_run: bool = False,
    repo: Optional[Text] = None,
    yes: bool = False,
    all: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Report:
    return _runtime.call(
        "cleanup branches",
        [
            _runtime.switch("--dry-run", dry_run),
            _runtime.value("--repo", repo),
            _runtime.switch("--yes", yes),
            _runtime.switch("--all", all),
        ],
        [*names],
        stdin=stdin,
    )


def caches(
    *,
    dry_run: bool = False,
    repo: Optional[Text] = None,
    yes: bool = False,
    machine: Optional[Union[bool, Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Report:
    return _runtime.call(
        "cleanup caches",
        [
            _runtime.switch("--dry-run", dry_run),
            _runtime.value("--repo", repo),
            _runtime.switch("--yes", yes),
            _runtime.optional_value("--machine", machine),
        ],
        stdin=stdin,
    )


def outputs(
    *spaces: Text,
    dry_run: bool = False,
    repo: Optional[Text] = None,
    yes: bool = False,
    machine: Optional[Union[bool, Text]] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Report:
    return _runtime.call(
        "cleanup outputs",
        [
            _runtime.switch("--dry-run", dry_run),
            _runtime.value("--repo", repo),
            _runtime.switch("--yes", yes),
            _runtime.optional_value("--machine", machine),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [*spaces],
        stdin=stdin,
    )


def spaces(
    *spaces: Text,
    dry_run: bool = False,
    repo: Optional[Text] = None,
    yes: bool = False,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Report:
    return _runtime.call(
        "cleanup spaces",
        [
            _runtime.switch("--dry-run", dry_run),
            _runtime.value("--repo", repo),
            _runtime.switch("--yes", yes),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [*spaces],
        stdin=stdin,
    )


_runtime.callable_module(__name__)
