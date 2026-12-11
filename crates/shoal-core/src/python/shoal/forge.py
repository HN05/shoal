# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Any, Literal, Optional, Union
from ._runtime import Passed, PathArg, Text
from . import _runtime
from .types import AllowedReactions, Capabilities, Written


def api(
    path: Text,
    *,
    method: Optional[Literal["GET", "POST", "PATCH", "PUT", "DELETE"]] = None,
    input: Optional[PathArg] = None,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Any:
    return _runtime.call(
        "forge api",
        [
            _runtime.value("--method", method),
            _runtime.value("--input", input),
            _runtime.value("--repo", repo),
        ],
        [path],
        stdin=stdin,
    )


def capabilities(
    *,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Capabilities:
    return _runtime.call("forge capabilities", [_runtime.value("--repo", repo)], stdin=stdin)


def download(
    url: Text,
    *,
    output: PathArg,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Union[Written, Passed]:
    return _runtime.call(
        "forge download",
        [_runtime.value("--output", output), _runtime.value("--repo", repo)],
        [url],
        stdin=stdin,
        passthrough=_runtime.given(output) and str(output) == "-",
    )


def reactions(
    *,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> AllowedReactions:
    return _runtime.call("forge reactions", [_runtime.value("--repo", repo)], stdin=stdin)
