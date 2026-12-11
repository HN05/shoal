# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Optional, Union
from . import _runtime
from .types import PythonPath


def path(*, stdin: Optional[Union[str, bytes]] = None) -> PythonPath:
    return _runtime.call("python path", [], stdin=stdin)
