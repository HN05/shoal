# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Literal, Optional, Union, overload
from ._runtime import Text
from . import _runtime
from .types import Alert, Cleared


def clear(*, stdin: Optional[Union[str, bytes]] = None) -> Cleared:
    return _runtime.call("alert clear", [], stdin=stdin)


@overload
def list(
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    unread: bool = False,
    follow: Literal[False] = False,
    keep_unread: bool = False,
    print: bool = False,
    limit: Optional[int] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Alert]: ...


@overload
def list(
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    unread: bool = False,
    follow: Literal[True],
    keep_unread: bool = False,
    print: bool = False,
    limit: Optional[int] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> _runtime.Stream[Alert]: ...


@overload
def list(
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    unread: bool = False,
    follow: bool,
    keep_unread: bool = False,
    print: bool = False,
    limit: Optional[int] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Union[List[Alert], _runtime.Stream[Alert]]: ...


def list(
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    all: bool = False,
    unread: bool = False,
    follow: bool = False,
    keep_unread: bool = False,
    print: bool = False,
    limit: Optional[int] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Union[List[Alert], _runtime.Stream[Alert]]:
    return _runtime.call(
        "alert list",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.switch("--all", all),
            _runtime.switch("--unread", unread),
            _runtime.switch("--follow", follow),
            _runtime.switch("--keep-unread", keep_unread),
            _runtime.switch("--print", print),
            _runtime.value("--limit", limit),
        ],
        stdin=stdin,
        stream_item=Alert if follow else None,
    )


def withdraw(
    id: int,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Alert:
    return _runtime.call(
        "alert withdraw",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [id],
        stdin=stdin,
    )
