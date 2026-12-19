# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Literal, Optional, Union
from ._runtime import Text
from . import _runtime
from .types import DemoStart, Forwarding, Listing, Screen, Sent, Stopping


def ls(
    *,
    workspace: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Listing:
    return _runtime.call(
        "demo ls",
        [
            _runtime.value("--workspace", workspace),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        stdin=stdin,
    )


def open(
    name: Optional[Text] = None,
    *,
    workspace: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Forwarding:
    return _runtime.call(
        "demo open",
        [
            _runtime.value("--workspace", workspace),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [name],
        stdin=stdin,
    )


def screen(
    name: Text,
    *,
    lines: Optional[int] = None,
    workspace: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Screen:
    return _runtime.call(
        "demo screen",
        [
            _runtime.value("--lines", lines),
            _runtime.value("--workspace", workspace),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [name],
        stdin=stdin,
    )


def send(
    name: Text,
    keys: Text,
    *,
    workspace: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Sent:
    return _runtime.call(
        "demo send",
        [
            _runtime.value("--workspace", workspace),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [name, keys],
        stdin=stdin,
    )


def start(
    name: Optional[Text] = None,
    *,
    preset: Optional[Literal["server", "web", "simulator"]] = None,
    scheme: Optional[Literal["http", "https"]] = None,
    open: bool = False,
    opener: Optional[Text] = None,
    port: Optional[List[Text]] = None,
    queue: bool = False,
    workspace: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    command: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> DemoStart:
    return _runtime.call(
        "demo start",
        [
            _runtime.value("--preset", preset),
            _runtime.value("--scheme", scheme),
            _runtime.switch("--open", open),
            _runtime.value("--opener", opener),
            _runtime.value("--port", port),
            _runtime.switch("--queue", queue),
            _runtime.value("--workspace", workspace),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [name],
        trailing=command,
        separated=False,
        stdin=stdin,
    )


def stop(
    name: Optional[Text] = None,
    *,
    workspace: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Stopping:
    return _runtime.call(
        "demo stop",
        [
            _runtime.value("--workspace", workspace),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [name],
        stdin=stdin,
    )
