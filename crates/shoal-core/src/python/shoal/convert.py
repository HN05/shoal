# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Optional, Union
from ._runtime import Text
from . import _runtime
from .types import AgentSwitch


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
