# Generated from Shoal's pinned commands by shoal-cli's tests: rewrite it with SHOAL_WRITE_PINS=1.
from __future__ import annotations

from typing import Optional, Union
from ._runtime import PathArg, Text
from . import _runtime
from .types import Skill, SkillChanged, SkillListing


def __call__() -> Skill:
    return _runtime.call("skill", [])


def add(
    path: PathArg,
    *,
    name: Optional[Text] = None,
    description: Optional[Text] = None,
    source: Optional[Text] = None,
    yes: bool = False,
) -> SkillChanged:
    return _runtime.call(
        "skill add",
        [
            _runtime.value("--name", name),
            _runtime.value("--description", description),
            _runtime.value("--source", source),
            _runtime.switch("--yes", yes),
        ],
        [path],
    )


def ls(*, machine: Optional[Union[bool, Text]] = None) -> SkillListing:
    return _runtime.call("skill ls", [_runtime.optional_value("--machine", machine)])


def rm(name: Text, *, source: Optional[Text] = None) -> SkillChanged:
    return _runtime.call("skill rm", [_runtime.value("--source", source)], [name])


_runtime.callable_module(__name__)
