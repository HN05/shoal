# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Literal, Optional
from ._runtime import Text
from . import _runtime
from .types import AgentSwitch, Converted


def agent(
    tool: Literal["codex", "claude", "opencode", "pi", "grok", "happy-claude", "happy-codex"],
    *,
    mode: Optional[Text] = None,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    model: Optional[Text] = None,
    effort: Optional[Text] = None,
    permission: Optional[List[Text]] = None,
    note: Optional[List[Text]] = None,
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
    )


def chat(
    *,
    mode: Optional[Text] = None,
    space: Optional[Text] = None,
    pr: Optional[Text] = None,
    issue: Optional[Text] = None,
    agent: Optional[Literal["codex", "claude", "opencode", "pi", "grok", "happy-claude", "happy-codex"]] = None,
    model: Optional[Text] = None,
    effort: Optional[Text] = None,
    permission: Optional[List[Text]] = None,
    note: Optional[List[Text]] = None,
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
    agent: Optional[Literal["codex", "claude", "opencode", "pi", "grok", "happy-claude", "happy-codex"]] = None,
    model: Optional[Text] = None,
    effort: Optional[Text] = None,
    permission: Optional[List[Text]] = None,
    note: Optional[List[Text]] = None,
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
    )
