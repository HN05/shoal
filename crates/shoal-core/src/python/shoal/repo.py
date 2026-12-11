# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Optional, Union
from ._runtime import PathArg, Text
from . import _runtime
from .types import (
    Grouped,
    Label,
    LocalConfig,
    MovedRepository,
    RemovedRepository,
    Repository,
    Start,
    SyncedRepository,
)


def add(
    source: Text,
    *,
    name: Optional[Text] = None,
    path: Optional[PathArg] = None,
    shared: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> Repository:
    return _runtime.call(
        "repo add",
        [
            _runtime.value("--name", name),
            _runtime.value("--path", path),
            _runtime.switch("--shared", shared),
        ],
        [source],
        stdin=stdin,
    )


def config(
    repository: Optional[Text] = None,
    *,
    stdin: Optional[Union[str, bytes]] = None,
) -> LocalConfig:
    return _runtime.call("repo config", [], [repository], stdin=stdin)


def labels(
    *,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Label]:
    return _runtime.call("repo labels", [_runtime.value("--repo", repo)], stdin=stdin)


def ls(*, stdin: Optional[Union[str, bytes]] = None) -> List[Grouped]:
    return _runtime.call("repo ls", [], stdin=stdin)


def move(
    root: Optional[PathArg] = None,
    *,
    regular_dir: bool = False,
    yes: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[MovedRepository]:
    return _runtime.call(
        "repo move",
        [_runtime.switch("--regular-dir", regular_dir), _runtime.switch("--yes", yes)],
        [root],
        stdin=stdin,
    )


def rename(
    repository: Optional[Text] = None,
    name: Optional[Text] = None,
    *,
    stdin: Optional[Union[str, bytes]] = None,
) -> Repository:
    return _runtime.call("repo rename", [], [repository, name], stdin=stdin)


def rm(
    repository: Optional[Text] = None,
    *,
    machine: Optional[List[Union[bool, Text]]] = None,
    all: bool = False,
    force: bool = False,
    yes: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[RemovedRepository]:
    return _runtime.call(
        "repo rm",
        [
            _runtime.optional_value("--machine", machine),
            _runtime.switch("--all", all),
            _runtime.switch("--force", force),
            _runtime.switch("--yes", yes),
        ],
        [repository],
        stdin=stdin,
    )


def setup(
    repository: Optional[Text] = None,
    *,
    here: bool = False,
    agent: Optional[Text] = None,
    model: Optional[Text] = None,
    effort: Optional[Text] = None,
    args: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Start:
    return _runtime.call(
        "repo setup",
        [
            _runtime.switch("--here", here),
            _runtime.value("--agent", agent),
            _runtime.value("--model", model),
            _runtime.value("--effort", effort),
        ],
        [repository],
        trailing=args,
        separated=False,
        stdin=stdin,
    )


def share(
    repository: Optional[Text] = None,
    *,
    stdin: Optional[Union[str, bytes]] = None,
) -> Repository:
    return _runtime.call("repo share", [], [repository], stdin=stdin)


def sync(
    repository: Optional[Text] = None,
    *,
    stdin: Optional[Union[str, bytes]] = None,
) -> SyncedRepository:
    return _runtime.call("repo sync", [], [repository], stdin=stdin)


def unshare(
    repository: Optional[Text] = None,
    *,
    stdin: Optional[Union[str, bytes]] = None,
) -> Repository:
    return _runtime.call("repo unshare", [], [repository], stdin=stdin)
