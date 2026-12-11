# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Optional, Union
from ._runtime import Text
from . import _runtime
from .types import Left, Membership, Overview2, Paired, Renamed, Revoked


def join(
    code: Optional[Text] = None,
    *,
    connect: Optional[Text] = None,
    name: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> Membership:
    return _runtime.call(
        "network join",
        [_runtime.value("--connect", connect), _runtime.value("--name", name)],
        [code],
        stdin=stdin,
    )


def leave(*, stdin: Optional[Union[str, bytes]] = None) -> Left:
    return _runtime.call("network leave", [], stdin=stdin)


def ls(*, stdin: Optional[Union[str, bytes]] = None) -> Overview2:
    return _runtime.call("network ls", [], stdin=stdin)


def pair(*, stdin: Optional[Union[str, bytes]] = None) -> Paired:
    return _runtime.call("network pair", [], stdin=stdin)


def rename(member: Text, name: Text, *, stdin: Optional[Union[str, bytes]] = None) -> Renamed:
    return _runtime.call("network rename", [], [member, name], stdin=stdin)


def revoke(member: Text, *, stdin: Optional[Union[str, bytes]] = None) -> Revoked:
    return _runtime.call("network revoke", [], [member], stdin=stdin)
