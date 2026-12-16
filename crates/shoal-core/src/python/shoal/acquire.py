# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Literal, Optional, Union
from ._runtime import Text
from . import _runtime
from .types import (
    ContainersAcquired,
    HoldAcquired,
    PortAcquired,
    ResourceAcquired,
    SecretAcquired,
    SimulatorAcquired,
)


def containers(
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    reason: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> ContainersAcquired:
    return _runtime.call(
        "acquire containers",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--reason", reason),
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
    reason: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> HoldAcquired:
    return _runtime.call(
        "acquire hold",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--name", name),
            _runtime.value("--reason", reason),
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
    port: Optional[int] = None,
    env: Optional[Text] = None,
    reason: Optional[Text] = None,
    on_conflict: Optional[Literal["auto", "suggest"]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> PortAcquired:
    return _runtime.call(
        "acquire port",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--port", port),
            _runtime.value("--env", env),
            _runtime.value("--reason", reason),
            _runtime.value("--on-conflict", on_conflict),
        ],
        [name],
        stdin=stdin,
    )


def repo(
    resource: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    name: Optional[Text] = None,
    reason: Optional[Text] = None,
    queue: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> ResourceAcquired:
    return _runtime.call(
        "acquire repo",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--name", name),
            _runtime.value("--reason", reason),
            _runtime.switch("--queue", queue),
        ],
        [resource],
        stdin=stdin,
    )


def resource(
    pool: Optional[Text] = None,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    member: Optional[Text] = None,
    mode: Optional[Literal["permit", "read", "write"]] = None,
    name: Optional[Text] = None,
    reason: Optional[Text] = None,
    queue: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> ResourceAcquired:
    return _runtime.call(
        "acquire resource",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--member", member),
            _runtime.value("--mode", mode),
            _runtime.value("--name", name),
            _runtime.value("--reason", reason),
            _runtime.switch("--queue", queue),
        ],
        [pool],
        stdin=stdin,
    )


def secret(
    name: Text,
    *,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    reason: Optional[Text] = None,
    queue: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> SecretAcquired:
    return _runtime.call(
        "acquire secret",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--reason", reason),
            _runtime.switch("--queue", queue),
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
    reason: Optional[Text] = None,
    queue: bool = False,
    profile: Optional[Text] = None,
    device: Optional[Text] = None,
    runtime: Optional[Text] = None,
    clean: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> SimulatorAcquired:
    return _runtime.call(
        "acquire sim",
        [
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--name", name),
            _runtime.value("--reason", reason),
            _runtime.switch("--queue", queue),
            _runtime.value("--profile", profile),
            _runtime.value("--device", device),
            _runtime.value("--runtime", runtime),
            _runtime.switch("--clean", clean),
        ],
        stdin=stdin,
    )
