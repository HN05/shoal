# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Optional, Union
from ._runtime import Text
from . import _runtime
from .types import Label


def ls(*, repo: Optional[Text] = None, stdin: Optional[Union[str, bytes]] = None) -> List[Label]:
    return _runtime.call("label ls", [_runtime.value("--repo", repo)], stdin=stdin)
