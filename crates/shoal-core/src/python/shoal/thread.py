# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Literal, Optional, Union
from ._runtime import PathArg, Text
from . import _runtime
from .types import Edit2, Thread, ThreadListing


def add(
    thread: Text,
    *edits: Text,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Edit2]:
    return _runtime.call(
        "thread add",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [thread, *edits],
        stdin=stdin,
    )


def forward(
    thread: Text,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    note: Optional[Text] = None,
    unlink: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Thread:
    return _runtime.call(
        "thread forward",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--note", note),
            _runtime.switch("--unlink", unlink),
        ],
        [thread],
        stdin=stdin,
    )


def invite(
    thread: Text,
    *spaces: Text,
    note: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Thread:
    return _runtime.call(
        "thread invite",
        [_runtime.value("--note", note)],
        [thread, *spaces],
        stdin=stdin,
    )


def list(
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    state: Optional[Literal["open", "resolved", "all"]] = None,
    print: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> ThreadListing:
    return _runtime.call(
        "thread list",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--state", state),
            _runtime.switch("--print", print),
        ],
        stdin=stdin,
    )


def open(
    name: Text,
    *,
    kind: Optional[Literal["question", "request", "review"]] = None,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    code: Optional[List[Text]] = None,
    severity: Optional[Literal["blocker", "should-fix", "nit"]] = None,
    body: Optional[Text] = None,
    body_file: Optional[PathArg] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Thread:
    return _runtime.call(
        "thread open",
        [
            _runtime.value("--kind", kind),
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--code", code),
            _runtime.value("--severity", severity),
            _runtime.value("--body", body),
            _runtime.value("--body-file", body_file),
        ],
        [name],
        stdin=stdin,
    )


def remove(
    thread: Text,
    *edits: Text,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Edit2]:
    return _runtime.call(
        "thread remove",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [thread, *edits],
        stdin=stdin,
    )


def resolve(
    thread: Text,
    outcome: Optional[Literal["answered", "done", "fixed", "false-positive", "wont-fix", "deferred", "duplicate", "withdrawn", "closed", "dismissed"]] = None,
    *,
    of: Optional[Text] = None,
    reason: Optional[Text] = None,
    issue: Optional[Text] = None,
    undo: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Thread:
    return _runtime.call(
        "thread resolve",
        [
            _runtime.value("--of", of),
            _runtime.value("--reason", reason),
            _runtime.value("--issue", issue),
            _runtime.switch("--undo", undo),
        ],
        [thread, outcome],
        stdin=stdin,
    )


def switch(
    thread: Optional[Text] = None,
    *,
    none: bool = False,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Optional[Thread]:
    return _runtime.call(
        "thread switch",
        [
            _runtime.switch("--none", none),
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [thread],
        stdin=stdin,
    )
