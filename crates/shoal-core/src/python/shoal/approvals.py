# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Optional, Union
from ._runtime import PathArg, Text
from . import _runtime
from .types import ApprovalRequest, Approvals


def __call__(
    number: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    approve: bool = False,
    deny: bool = False,
    escalate: bool = False,
    withdraw: bool = False,
    title: Optional[Text] = None,
    body: Optional[Text] = None,
    body_file: Optional[PathArg] = None,
    name: Optional[Text] = None,
    color: Optional[Text] = None,
    description: Optional[Text] = None,
    reason: Optional[Text] = None,
    duplicate_of: Optional[Text] = None,
    duplicate_of_approval: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Approvals:
    return _runtime.call(
        "approvals",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--approve", approve),
            _runtime.switch("--deny", deny),
            _runtime.switch("--escalate", escalate),
            _runtime.switch("--withdraw", withdraw),
            _runtime.value("--title", title),
            _runtime.value("--body", body),
            _runtime.value("--body-file", body_file),
            _runtime.value("--name", name),
            _runtime.value("--color", color),
            _runtime.value("--description", description),
            _runtime.value("--reason", reason),
            _runtime.value("--duplicate-of", duplicate_of),
            _runtime.value("--duplicate-of-approval", duplicate_of_approval),
        ],
        [number],
        stdin=stdin,
    )


def withdraw(number: Text, *, stdin: Optional[Union[str, bytes]] = None) -> ApprovalRequest:
    return _runtime.call("approvals withdraw", [], [number], stdin=stdin)


_runtime.callable_module(__name__)
