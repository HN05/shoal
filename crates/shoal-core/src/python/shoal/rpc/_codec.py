# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
"""Convert between the public API's JSON values and the generated types."""
from __future__ import annotations

import dataclasses
import enum
import typing
from typing import Any, Dict, List, Optional, Tuple

WIDE = "wide"
"""Marks a 64-bit integer, which travels as a decimal string."""

Wide = typing.Annotated[int, WIDE]

_TAG = "_tag"


class Mismatch(Exception):
    """A JSON value that has another shape than its declared type."""

    def __init__(self, where: str, expected: str, found: Any) -> None:
        super().__init__(f"{where}: {expected} expected, not {found!r}")
        self.where = where


def named(json: str, **options: Any) -> Any:
    """A dataclass field read from the JSON key `json`, which a Python
    keyword cannot spell."""
    return dataclasses.field(metadata={"json": json}, **options)


@dataclasses.dataclass(frozen=True)
class _Field:
    name: str
    json: str
    kind: Any
    required: bool


_FIELDS: Dict[type, List[_Field]] = {}


def _fields(kind: type) -> List[_Field]:
    if kind not in _FIELDS:
        hints = typing.get_type_hints(kind, include_extras=True)
        _FIELDS[kind] = [
            _Field(each.name, each.metadata.get("json") or each.name, hints[each.name],
                   each.default is dataclasses.MISSING)
            for each in dataclasses.fields(kind)
        ]
    return _FIELDS[kind]


def _tag(kind: Any) -> Optional[Tuple[str, str]]:
    return getattr(kind, _TAG, None) if isinstance(kind, type) else None


def decode(kind: Any, value: Any, where: str = "$") -> Any:
    """`value`, decoded JSON, as the type `kind`."""
    if kind is Any:
        return value
    if kind is None or kind is type(None):
        return _checked(value is None, value, where, "null")
    origin = typing.get_origin(kind)
    arguments = typing.get_args(kind)
    if origin is typing.Annotated:
        if WIDE in arguments[1:]:
            wide = isinstance(value, str) and value.lstrip("-").isdigit()
            return int(_checked(wide, value, where, "a decimal string"))
        return decode(arguments[0], value, where)
    if kind is bool:
        return _checked(isinstance(value, bool), value, where, "a bool")
    if kind is int:
        integer = isinstance(value, int) and not isinstance(value, bool)
        return _checked(integer, value, where, "an integer")
    if kind is float:
        number = isinstance(value, (int, float)) and not isinstance(value, bool)
        return float(_checked(number, value, where, "a number"))
    if kind is str:
        return _checked(isinstance(value, str), value, where, "a string")
    if origin is typing.Literal:
        return _checked(value in arguments, value, where, " or ".join(map(repr, arguments)))
    if origin is typing.Union:
        return _decode_union(arguments, value, where)
    if origin is list:
        _checked(isinstance(value, list), value, where, "a list")
        return [decode(arguments[0], each, f"{where}[{index}]") for index, each in enumerate(value)]
    if origin is tuple:
        pair = isinstance(value, list) and len(value) == len(arguments)
        _checked(pair, value, where, f"a list of {len(arguments)}")
        return tuple(decode(each_kind, each, f"{where}[{index}]")
                     for index, (each_kind, each) in enumerate(zip(arguments, value)))
    if origin is dict:
        _checked(isinstance(value, dict), value, where, "an object")
        return {key: decode(arguments[1], each, f"{where}.{key}") for key, each in value.items()}
    if isinstance(kind, type) and issubclass(kind, enum.Enum):
        try:
            return kind(value)
        except ValueError:
            raise Mismatch(where, f"a {kind.__name__}", value) from None
    if dataclasses.is_dataclass(kind):
        return _decode_record(kind, value, where)
    raise TypeError(f"the bindings decode no {kind!r}")


def _checked(holds: bool, value: Any, where: str, expected: str) -> Any:
    if not holds:
        raise Mismatch(where, expected, value)
    return value


def _decode_union(members: Tuple[Any, ...], value: Any, where: str) -> Any:
    if value is None and type(None) in members:
        return None
    tagged = [member for member in members if _tag(member) is not None]
    if tagged and isinstance(value, dict):
        for member in tagged:
            field, tag = _tag(member)
            if value.get(field) == tag:
                return decode(member, value, where)
    mismatches = []
    for member in members:
        if member is type(None):
            continue
        try:
            return decode(member, value, where)
        except Mismatch as mismatch:
            mismatches.append(mismatch)
    # The member that read furthest is the one the value meant.
    raise max(mismatches, key=lambda mismatch: len(mismatch.where))


def _decode_record(kind: type, value: Any, where: str) -> Any:
    _checked(isinstance(value, dict), value, where, "an object")
    fields = _fields(kind)
    known = {each.json for each in fields}
    for key in value:
        if key not in known:
            raise Mismatch(f"{where}.{key}", f"a field of {kind.__name__}", value[key])
    decoded = {}
    for each in fields:
        if each.json in value:
            decoded[each.name] = decode(each.kind, value[each.json], f"{where}.{each.json}")
        elif each.required:
            raise Mismatch(f"{where}.{each.json}", f"a field of {kind.__name__}", None)
    return kind(**decoded)


def encode(kind: Any, value: Any) -> Any:
    """`value`, of the type `kind` or its JSON spelling, as a JSON value."""
    if value is None or kind is Any:
        return value
    origin = typing.get_origin(kind)
    arguments = typing.get_args(kind)
    if origin is typing.Annotated:
        if WIDE in arguments[1:] and isinstance(value, int) and not isinstance(value, bool):
            return str(value)
        return encode(arguments[0], value)
    if isinstance(value, enum.Enum):
        return value.value
    if origin is typing.Union:
        members = [member for member in arguments if member is not type(None)]
        for member in members:
            if isinstance(member, type) and isinstance(value, member):
                return encode(member, value)
        if isinstance(value, dict):
            for member in members:
                tag = _tag(member)
                if tag is not None and value.get(tag[0]) == tag[1]:
                    return encode(member, value)
        wide = any(WIDE in typing.get_args(member)[1:] for member in members)
        if wide and isinstance(value, int) and not isinstance(value, bool):
            return str(value)
        return encode(members[0], value) if len(members) == 1 else value
    if origin in (list, tuple):
        items = arguments if origin is tuple else [arguments[0]] * len(value)
        return [encode(each_kind, each) for each_kind, each in zip(items, value)]
    if origin is dict:
        return {key: encode(arguments[1], each) for key, each in value.items()}
    if dataclasses.is_dataclass(kind):
        return _encode_record(kind, value)
    return value


def _encode_record(kind: type, value: Any) -> Dict[str, Any]:
    encoded = {}
    for each in _fields(kind):
        if dataclasses.is_dataclass(value):
            field = getattr(value, each.name)
        else:
            field = value.get(each.json, value.get(each.name))
        if field is not None:
            encoded[each.json] = encode(each.kind, field)
    return encoded
