# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import List, Optional, Union
from ._runtime import Text
from . import _runtime
from .types import Label, LabelDeletion, LabelOutcome


def create(
    name: Text,
    *,
    color: Optional[Text] = None,
    description: Optional[Text] = None,
    exclusive: bool = False,
    no_exclusive: bool = False,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> LabelOutcome:
    return _runtime.call(
        "label create",
        [
            _runtime.value("--color", color),
            _runtime.value("--description", description),
            _runtime.switch("--exclusive", exclusive),
            _runtime.switch("--no-exclusive", no_exclusive),
            _runtime.value("--repo", repo),
        ],
        [name],
        stdin=stdin,
    )


def delete(
    name: Text,
    *,
    repo: Optional[Text] = None,
    yes: bool = False,
    stdin: Optional[Union[str, bytes]] = None,
) -> LabelDeletion:
    return _runtime.call(
        "label delete",
        [_runtime.value("--repo", repo), _runtime.switch("--yes", yes)],
        [name],
        stdin=stdin,
    )


def edit(
    label: Text,
    *,
    name: Optional[Text] = None,
    color: Optional[Text] = None,
    description: Optional[Text] = None,
    exclusive: bool = False,
    no_exclusive: bool = False,
    repo: Optional[Text] = None,
    stdin: Optional[Union[str, bytes]] = None,
) -> LabelOutcome:
    return _runtime.call(
        "label edit",
        [
            _runtime.value("--name", name),
            _runtime.value("--color", color),
            _runtime.value("--description", description),
            _runtime.switch("--exclusive", exclusive),
            _runtime.switch("--no-exclusive", no_exclusive),
            _runtime.value("--repo", repo),
        ],
        [label],
        stdin=stdin,
    )


def ls(*, repo: Optional[Text] = None, stdin: Optional[Union[str, bytes]] = None) -> List[Label]:
    return _runtime.call("label ls", [_runtime.value("--repo", repo)], stdin=stdin)
