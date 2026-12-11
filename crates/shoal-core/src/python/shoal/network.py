# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Optional
from ._runtime import Text
from . import _runtime
from .types import Left, Membership, Overview2, Paired, Renamed, Revoked


def join(
    code: Optional[Text] = None,
    *,
    connect: Optional[Text] = None,
    name: Optional[Text] = None,
) -> Membership:
    return _runtime.call(
        "network join",
        [_runtime.value("--connect", connect), _runtime.value("--name", name)],
        [code],
    )


def leave() -> Left:
    return _runtime.call("network leave", [])


def ls() -> Overview2:
    return _runtime.call("network ls", [])


def pair() -> Paired:
    return _runtime.call("network pair", [])


def rename(member: Text, name: Text) -> Renamed:
    return _runtime.call("network rename", [], [member, name])


def revoke(member: Text) -> Revoked:
    return _runtime.call("network revoke", [], [member])
