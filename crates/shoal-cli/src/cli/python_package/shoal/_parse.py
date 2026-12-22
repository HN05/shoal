"""Read JSON values as the package's declared types."""
from __future__ import annotations

import copy
import dataclasses
import typing
from typing import Any, Dict, List, Optional, Union

_REQUIRED = object()


def field(*, json: Optional[str] = None, absent: Any = _REQUIRED) -> Any:
    """A dataclass field read from the JSON key `json`, else from its own
    name. `absent` is the JSON that a missing key reads as; without it, the
    key is required."""
    return dataclasses.field(metadata={"json": json, "absent": absent})


class _Mismatch(Exception):
    def __init__(self, where: str, expected: str, found: Any) -> None:
        super().__init__(f"{where}: {expected} expected, not {found!r}")
        self.where = where
        self.expected = expected
        self.found = found


def parse(kind: Any, document: Any, where: str = "$") -> Any:
    """`document`, decoded JSON, read as the type `kind`. Raises `_Mismatch`
    where it has another shape."""
    if kind is Any:
        return document
    if kind is type(None):
        return _checked(document is None, document, where, "null")
    if kind is bool:
        return _checked(isinstance(document, bool), document, where, "a bool")
    if kind is int:
        integer = isinstance(document, int) and not isinstance(document, bool)
        return _checked(integer, document, where, "an integer")
    if kind is float:
        number = isinstance(document, (int, float)) and not isinstance(document, bool)
        return float(_checked(number, document, where, "a number"))
    if kind is str:
        return _checked(isinstance(document, str), document, where, "a string")
    origin = typing.get_origin(kind)
    arguments = typing.get_args(kind)
    if origin is Union:
        return _parse_union(arguments, document, where)
    if origin is typing.Literal:
        literal = any(document == each and type(document) is type(each) for each in arguments)
        expected = " or ".join(repr(each) for each in arguments)
        return _checked(literal, document, where, expected)
    if origin is list:
        _checked(isinstance(document, list), document, where, "a list")
        return [parse(arguments[0], each, f"{where}[{index}]")
                for index, each in enumerate(document)]
    if origin is tuple:
        pair = isinstance(document, list) and len(document) == len(arguments)
        _checked(pair, document, where, f"a list of {len(arguments)}")
        return tuple(parse(each_kind, each, f"{where}[{index}]")
                     for index, (each_kind, each) in enumerate(zip(arguments, document)))
    if origin is dict:
        _checked(isinstance(document, dict), document, where, "an object")
        return {key: parse(arguments[1], each, f"{where}.{key}") for key, each in document.items()}
    if dataclasses.is_dataclass(kind):
        return _parse_object(kind, document, where)
    raise TypeError(f"the module reads no {kind!r}")


def _checked(holds: bool, document: Any, where: str, expected: str) -> Any:
    if not holds:
        raise _Mismatch(where, expected, document)
    return document


def _parse_union(members: Any, document: Any, where: str) -> Any:
    if document is None and type(None) in members:
        return None
    mismatches = []
    for member in members:
        if member is type(None):
            continue
        try:
            return parse(member, document, where)
        except _Mismatch as mismatch:
            mismatches.append(mismatch)
    # The member that read furthest is the one the document meant.
    raise max(mismatches, key=lambda mismatch: len(mismatch.where))


@dataclasses.dataclass(frozen=True)
class _Field:
    name: str
    json: str
    kind: Any
    absent: Any


_FIELDS: Dict[type, List[_Field]] = {}


def _fields(kind: type) -> List[_Field]:
    if kind not in _FIELDS:
        hints = typing.get_type_hints(kind)
        _FIELDS[kind] = [
            _Field(each.name, each.metadata.get("json") or each.name, hints[each.name],
                   each.metadata.get("absent", _REQUIRED))
            for each in dataclasses.fields(kind)
        ]
    return _FIELDS[kind]


def _parse_object(kind: type, document: Any, where: str) -> Any:
    _checked(isinstance(document, dict), document, where, "an object")
    fields = _fields(kind)
    known = {each.json for each in fields}
    for key in document:
        if key not in known:
            raise _Mismatch(f"{where}.{key}", f"no field of {kind.__name__}", document[key])
    values = {}
    for each in fields:
        if each.json in document:
            values[each.name] = parse(each.kind, document[each.json], f"{where}.{each.json}")
        elif each.absent is not _REQUIRED:
            values[each.name] = parse(each.kind, copy.deepcopy(each.absent),
                                      f"{where}.{each.json}")
        else:
            raise _Mismatch(f"{where}.{each.json}", f"a field of {kind.__name__}", None)
    return kind(**values)
