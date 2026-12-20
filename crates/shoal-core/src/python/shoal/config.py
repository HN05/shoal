# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Literal, Optional, Union
from ._runtime import PathArg, Text
from . import _runtime
from .types import ConfigCheck, ConfigEdit, ConfigInstalled, Entry, Reference2, Reloaded


def check(
    file: Optional[PathArg] = None,
    *,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> ConfigCheck:
    return _runtime.call("config check", [_runtime.value("--repo", repo)], [file], stdin=stdin)


def install(
    name: Optional[Literal["default"]] = None,
    *,
    stdin: Optional[Union[str, bytes]] = None,
) -> ConfigInstalled:
    return _runtime.call("config install", [], [name], stdin=stdin)


def reference(*, stdin: Optional[Union[str, bytes]] = None) -> Reference2:
    return _runtime.call("config reference", [], stdin=stdin)


def reload(*, stdin: Optional[Union[str, bytes]] = None) -> Reloaded:
    return _runtime.call("config reload", [], stdin=stdin)


def reset(*, stdin: Optional[Union[str, bytes]] = None) -> ConfigInstalled:
    return _runtime.call("config reset", [], stdin=stdin)


def set(
    *assignments: Text,
    repo: Optional[Text] = None,
    shared: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> ConfigEdit:
    return _runtime.call(
        "config set",
        [_runtime.value("--repo", repo), _runtime.switch("--shared", shared)],
        [*assignments],
        stdin=stdin,
    )


def show(
    workspace: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> List[Entry]:
    return _runtime.call(
        "config show",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--repo", repo),
        ],
        [workspace],
        stdin=stdin,
    )


def unset(
    *keys: Text,
    repo: Optional[Text] = None,
    shared: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> ConfigEdit:
    return _runtime.call(
        "config unset",
        [_runtime.value("--repo", repo), _runtime.switch("--shared", shared)],
        [*keys],
        stdin=stdin,
    )
