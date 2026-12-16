# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Optional, Union
from ._runtime import Text
from . import _runtime
from .types import Released, Releases


def __call__(
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Releases:
    return _runtime.call(
        "release",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        stdin=stdin,
    )


def containers(
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Releases:
    return _runtime.call(
        "release containers",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        stdin=stdin,
    )


def hold(
    thread: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    name: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Released:
    return _runtime.call(
        "release hold",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--name", name),
        ],
        [thread],
        stdin=stdin,
    )


def port(
    name: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Releases:
    return _runtime.call(
        "release port",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [name],
        stdin=stdin,
    )


def repo(
    pool: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    name: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Releases:
    return _runtime.call(
        "release repo",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--name", name),
        ],
        [pool],
        stdin=stdin,
    )


def resource(
    pool: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    name: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Releases:
    return _runtime.call(
        "release resource",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--name", name),
        ],
        [pool],
        stdin=stdin,
    )


def secret(
    name: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Releases:
    return _runtime.call(
        "release secret",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
        ],
        [name],
        stdin=stdin,
    )


def sim(
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    name: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Releases:
    return _runtime.call(
        "release sim",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--name", name),
        ],
        stdin=stdin,
    )


_runtime.callable_module(__name__)
