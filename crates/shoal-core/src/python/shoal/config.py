# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Literal, Optional
from ._runtime import PathArg, Text
from . import _runtime
from .types import ConfigCheck, ConfigEdit, ConfigInstalled, Entry, Reference, Reloaded, Started


def check(file: Optional[PathArg] = None, *, repo: Optional[Text] = None) -> ConfigCheck:
    return _runtime.call("config check", [_runtime.value("--repo", repo)], [file])


def install(name: Optional[Literal["default"]] = None) -> ConfigInstalled:
    return _runtime.call("config install", [], [name])


def reference() -> Reference:
    return _runtime.call("config reference", [])


def reload() -> Reloaded:
    return _runtime.call("config reload", [])


def reset() -> ConfigInstalled:
    return _runtime.call("config reset", [])


def set(*assignments: Text, repo: Optional[Text] = None, shared: bool = False) -> ConfigEdit:
    return _runtime.call(
        "config set",
        [_runtime.value("--repo", repo), _runtime.switch("--shared", shared)],
        [*assignments],
    )


def setup(
    *,
    here: bool = False,
    agent: Optional[Literal["codex", "claude", "opencode", "pi", "grok", "happy-claude", "happy-codex"]] = None,
    model: Optional[Text] = None,
    effort: Optional[Text] = None,
    args: Optional[List[Text]] = None,
) -> Started:
    return _runtime.call(
        "config setup",
        [
            _runtime.switch("--here", here),
            _runtime.value("--agent", agent),
            _runtime.value("--model", model),
            _runtime.value("--effort", effort),
        ],
        [],
        trailing=args,
    )


def show(
    workspace: Optional[Text] = None,
    *,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    repo: Optional[Text] = None,
) -> List[Entry]:
    return _runtime.call(
        "config show",
        [
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--repo", repo),
        ],
        [workspace],
    )


def unset(*keys: Text, repo: Optional[Text] = None, shared: bool = False) -> ConfigEdit:
    return _runtime.call(
        "config unset",
        [_runtime.value("--repo", repo), _runtime.switch("--shared", shared)],
        [*keys],
    )
