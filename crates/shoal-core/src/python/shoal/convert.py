# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Optional, Union
from ._runtime import Text
from . import _runtime
from .types import AgentSwitch, Converted


def agent(
    tool: Text,
    *,
    mode: Optional[Text] = None,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    model: Optional[Text] = None,
    effort: Optional[Text] = None,
    permission: Optional[List[Text]] = None,
    note: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> AgentSwitch:
    return _runtime.call(
        "convert agent",
        [
            _runtime.value("--mode", mode),
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--model", model),
            _runtime.value("--effort", effort),
            _runtime.value("--permission", permission),
        ],
        [tool],
        trailing=note,
        separated=False,
        stdin=stdin,
    )


def chat(
    *,
    mode: Optional[Text] = None,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    agent: Optional[Text] = None,
    model: Optional[Text] = None,
    effort: Optional[Text] = None,
    permission: Optional[List[Text]] = None,
    note: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Converted:
    return _runtime.call(
        "convert chat",
        [
            _runtime.value("--mode", mode),
            _runtime.value("--space", space),
            _runtime.value("--pr", pr),
            _runtime.value("--issue", issue),
            _runtime.value("--agent", agent),
            _runtime.value("--model", model),
            _runtime.value("--effort", effort),
            _runtime.value("--permission", permission),
        ],
        [],
        trailing=note,
        separated=False,
        stdin=stdin,
    )


def workspace(
    branch: Optional[Text] = None,
    *,
    issue: Optional[Text] = None,
    base: Optional[Text] = None,
    skip_setup: bool = False,
    yes: bool = False,
    mode: Optional[Text] = None,
    space: Optional[Text] = None,
    agent: Optional[Text] = None,
    model: Optional[Text] = None,
    effort: Optional[Text] = None,
    permission: Optional[List[Text]] = None,
    note: Optional[List[Text]] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Converted:
    return _runtime.call(
        "convert workspace",
        [
            _runtime.value("--issue", issue),
            _runtime.value("--base", base),
            _runtime.switch("--skip-setup", skip_setup),
            _runtime.switch("--yes", yes),
            _runtime.value("--mode", mode),
            _runtime.value("--space", space),
            _runtime.value("--agent", agent),
            _runtime.value("--model", model),
            _runtime.value("--effort", effort),
            _runtime.value("--permission", permission),
        ],
        [branch],
        trailing=note,
        separated=False,
        stdin=stdin,
    )
