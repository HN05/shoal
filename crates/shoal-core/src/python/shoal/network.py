# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Optional, Union
from ._runtime import Text
from . import _runtime
from .types import Left, Membership, NetworkListing, NetworkRevoked, Paired, Renamed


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


def ls(*, devices: bool = False, stdin: Optional[Union[str, bytes]] = None) -> NetworkListing:
    return _runtime.call("network ls", [_runtime.switch("--devices", devices)], stdin=stdin)


def pair(*, stdin: Optional[Union[str, bytes]] = None) -> Paired:
    return _runtime.call("network pair", [], stdin=stdin)


def rename(member: Text, name: Text, *, stdin: Optional[Union[str, bytes]] = None) -> Renamed:
    return _runtime.call("network rename", [], [member, name], stdin=stdin)


def revoke(
    target: Optional[Text] = None,
    *,
    devices: bool = False,
    all: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> NetworkRevoked:
    return _runtime.call(
        "network revoke",
        [_runtime.switch("--devices", devices), _runtime.switch("--all", all)],
        [target],
        stdin=stdin,
    )
