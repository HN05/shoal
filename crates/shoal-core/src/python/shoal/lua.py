# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Optional, Union
from . import _runtime
from .types import LuaPath


def path(*, stdin: Optional[Union[str, bytes]] = None) -> LuaPath:
    return _runtime.call("lua path", [], stdin=stdin)
