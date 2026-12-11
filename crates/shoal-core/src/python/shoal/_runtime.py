"""Runs `shoal` commands and reads what they print as typed values.

The generated modules call `call` with each command's path and encoded
arguments; `parse` reads JSON into the types that `types` declares.
"""
from __future__ import annotations

import copy
import dataclasses
import json
import os
import subprocess
import sys
import types
import typing
from pathlib import Path
from typing import Any, Dict, List, NoReturn, Optional, Union

Text = Union[str, int]
PathArg = Union[str, "os.PathLike[str]"]

EXECUTABLE = "shoal"
EXIT_BUSY = 2
APPROVAL_CODES = ("approval_pending", "approval_denied")
# The daemon writes the release the package comes from beside it.
RELEASE_FILE = Path(__file__).with_name("RELEASE")


class ShoalError(Exception):
    """A command failed. `code` names how, as Shoal's JSON error does."""

    def __init__(self, code: str, message: str) -> None:
        super().__init__(f"{code}: {message}")
        self.code = code
        self.message = message


class ApprovalPending(ShoalError):
    """The command waits for the approval of `request`; run it again once
    it is approved."""

    def __init__(self, code: str, message: str, request: Optional[Any] = None) -> None:
        super().__init__(code, message)
        self.request = request


class ApprovalDenied(ShoalError):
    """The approval the command waited for, `request`, was denied."""

    def __init__(self, code: str, message: str, request: Optional[Any] = None) -> None:
        super().__init__(code, message)
        self.request = request


class Held(ShoalError):
    """The hub holds the request for each machine of `held` until it comes
    online. `output` is what the command printed besides, if anything."""

    def __init__(self, held: List[Any], output: Optional[Any]) -> None:
        machines = ", ".join(sorted({entry.name for entry in held}))
        super().__init__("held", f"the hub holds the request for {machines}")
        self.held = held
        self.output = output


class OutputMismatch(ShoalError):
    """The command printed what the module cannot read: the module and the
    `shoal` binary come from different releases."""

    def __init__(self, message: str) -> None:
        super().__init__("output_mismatch", message)


_REQUIRED = object()


def field(*, json: Optional[str] = None, absent: Any = _REQUIRED) -> Any:
    """A dataclass field read from the JSON key `json`, else from its own
    name. `absent` is the JSON that a missing key reads as; without it, the
    key is required."""
    return dataclasses.field(metadata={"json": json, "absent": absent})


def switch(flag: str, on: bool) -> List[str]:
    return [flag] if on else []


def count(flag: str, times: int) -> List[str]:
    return [flag] * times


def value(flag: str, given: Any) -> List[str]:
    return [f"{flag}={text(each)}" for each in _each(given)]


def optional_value(flag: str, given: Any) -> List[str]:
    encoded = []
    for each in _each(given):
        if each is True:
            encoded.append(flag)
        elif each is not False:
            encoded.append(f"{flag}={text(each)}")
    return encoded


def values(flag: str, given: Any, arity: int) -> List[str]:
    if given is None:
        return []
    occurrences = [given] if isinstance(given, tuple) else list(given)
    encoded = []
    for occurrence in occurrences:
        if len(occurrence) != arity:
            raise ValueError(f"{flag} takes {arity} values at a time, not {occurrence!r}")
        encoded += [flag, *(text(each) for each in occurrence)]
    return encoded


def delimited(flag: str, given: Any, delimiter: str) -> List[str]:
    items = _each(given)
    return [f"{flag}={delimiter.join(text(each) for each in items)}"] if items else []


def text(given: Any) -> str:
    """An argument's value as the command line takes it."""
    if isinstance(given, bool):
        raise TypeError(f"no value is a bool: {given!r}")
    if isinstance(given, (str, int, float)):
        return str(given)
    if isinstance(given, os.PathLike):
        return os.fspath(given)
    raise TypeError(f"no argument takes {given!r}")


def _each(given: Any) -> List[Any]:
    if given is None:
        return []
    if isinstance(given, (list, tuple)):
        return list(given)
    return [given]


@dataclasses.dataclass(frozen=True)
class Passed:
    """What a command printed in a mode that prints what it runs or fetches,
    such as `shoal run <name>`, instead of its JSON output."""
    status: int
    stdout: bytes
    stderr: bytes


def call(path: str, options: List[List[str]], positionals: Any = (),
         trailing: Optional[Any] = None, separated: bool = True,
         missing: bool = False, stdin: Optional[Union[str, bytes]] = None,
         passthrough: bool = False) -> Any:
    """Run `shoal <path>` with `options`, the encoded flags, `positionals`
    and the `trailing` values, and read what it prints as the command's
    output.

    `separated` puts the positionals after `--`, which a command without
    trailing values and without missing positionals reads the same way. With
    `missing`, the command fills its positionals from the last, so a missing
    one may come before a given one. `stdin` is what the command reads from
    standard input, which is empty without it. With `passthrough`, the
    command prints what it runs or fetches, which returns as it is."""
    words = _positionals(positionals, missing)
    argv = _argv(path, options, words, trailing, separated)
    ran = subprocess.run(argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                         **_input(stdin))
    if passthrough:
        return _passed(ran.returncode, ran.stdout, ran.stderr)
    return result(path, ran.returncode, ran.stdout.decode("utf-8", "replace"),
                  ran.stderr.decode("utf-8", "replace"))


def _argv(path: str, options: List[List[str]], words: List[str], trailing: Any,
          separated: bool) -> List[str]:
    """The command line: the flags, then `--json`, which ends a flag whose
    value is optional before a positional without `--`, then the positionals
    and the trailing values after `--`."""
    argv = [EXECUTABLE, *path.split(" ")]
    for encoded in options:
        argv += encoded
    argv.append("--json")
    if separated:
        argv += ["--", *words] if words else []
    else:
        argv += _unseparated(words)
    rest = [text(each) for each in _each(trailing)]
    return argv + (["--", *rest] if rest else [])


def _input(stdin: Optional[Union[str, bytes]]) -> Dict[str, Any]:
    if stdin is None:
        return {"stdin": subprocess.DEVNULL}
    return {"input": stdin.encode("utf-8") if isinstance(stdin, str) else stdin}


def given(value: Any) -> bool:
    """Whether an argument puts anything on the command line: an empty list
    puts nothing, as leaving it out does."""
    return bool(_each(value))


def _positionals(given: Any, missing: bool) -> List[str]:
    words = []
    skipped = False
    for each in given:
        if each is None:
            skipped = True
            continue
        if skipped and not missing:
            raise TypeError("give each positional argument before a later one")
        words.append(text(each))
    return words


def _unseparated(words: List[str]) -> List[str]:
    """Positionals that no `--` may precede: one starting with `-` would read
    as a flag."""
    for word in words:
        if word.startswith("-"):
            raise ValueError(f"this command cannot take the positional value {word!r}, "
                             "which starts with '-'")
    return words


def _passed(status: int, stdout: bytes, stderr: bytes) -> Passed:
    """What a command in a passthrough mode printed, unless Shoal itself
    failed, waits for an approval or was held, which raise as for any
    command: then the command ran nothing."""
    if status != 0:
        error = _json_error(stderr.decode("utf-8", "replace"))
        if error is not None:
            raise _error(error)
    try:
        documents = _documents(stdout.decode("utf-8", "replace"))
    except ValueError:
        documents = []
    _raise_approvals(status, documents)
    held = [_held(document) for document in documents]
    if held and all(entry is not None for entry in held):
        raise Held(held, None)
    return Passed(status, stdout, stderr)


def result(path: str, status: int, stdout: str, stderr: str) -> Any:
    """What `shoal <path>` returns or raises, from how it exited and what it
    printed."""
    from . import _outputs

    if status != 0:
        error = _json_error(stderr)
        if error is not None:
            raise _error(error)
    try:
        documents: Optional[List[Any]] = _documents(stdout)
    except ValueError:
        documents = None
    if status != 0 and not documents:
        raise ShoalError("command_failed", stderr.strip() or f"exit status {status}")
    if documents is None:
        _mismatch(path, "$", "JSON", stdout[:200])
    if stderr.strip():
        sys.stderr.write(stderr)
    _raise_approvals(status, documents)
    held = [entry for entry in map(_held, documents) if entry is not None]
    outputs = [document for document in documents if _held(document) is None]
    read = _reader(path, _outputs.OUTPUTS[path])
    if path in _outputs.LINES:
        parsed: Any = [read(document) for document in outputs]
    elif len(outputs) == 1:
        parsed = read(outputs[0])
    elif held and not outputs:
        parsed = None
    else:
        _mismatch(path, "$", "one JSON document", f"{len(outputs)} of them")
    if held:
        raise Held(held, parsed)
    return parsed


def _reader(path: str, output: Any) -> Any:
    def read(document: Any) -> Any:
        try:
            return parse(output, document)
        except _Mismatch as mismatch:
            _mismatch(path, mismatch.where, mismatch.expected, mismatch.found)
    return read


def _json_error(stderr: str) -> Optional[Any]:
    from . import _outputs

    lines = [line for line in stderr.splitlines() if line.strip()]
    if not lines:
        return None
    try:
        return parse(_outputs.ERROR, json.loads(lines[-1]))
    except (ValueError, _Mismatch):
        return None


def _error(error: Any) -> ShoalError:
    code, message = error.error.code, error.error.message
    if code == "approval_pending":
        return ApprovalPending(code, message)
    if code == "approval_denied":
        return ApprovalDenied(code, message)
    return ShoalError(code, message)


def _raise_approvals(status: int, documents: List[Any]) -> None:
    """Raise the approval that a command waits for or was denied, which it
    prints with the busy exit status."""
    if status == EXIT_BUSY:
        for document in documents:
            _raise_approval(document)


def _raise_approval(document: Any) -> None:
    from . import _outputs

    if not (isinstance(document, dict) and document.get("code") in APPROVAL_CODES):
        return
    try:
        outcome = parse(_outputs.APPROVAL, document)
    except _Mismatch:
        return
    request = outcome.request
    selector = getattr(request, "selector", None)
    message = outcome.message or f"approval request {selector}"
    kind = ApprovalPending if outcome.code == "approval_pending" else ApprovalDenied
    raise kind(outcome.code, message, request)


def _held(document: Any) -> Optional[Any]:
    from . import _outputs

    try:
        return parse(_outputs.HELD, document)
    except _Mismatch:
        return None


def _documents(stdout: str) -> List[Any]:
    decoder = json.JSONDecoder()
    documents = []
    index = 0
    while True:
        while index < len(stdout) and stdout[index].isspace():
            index += 1
        if index == len(stdout):
            return documents
        document, index = decoder.raw_decode(stdout, index)
        documents.append(document)


def _mismatch(path: str, where: str, expected: str, found: Any) -> NoReturn:
    raise OutputMismatch(
        f"`shoal {path}` printed what this module cannot read: at {where}, "
        f"{expected} was expected, not {found!r}. The module is from Shoal "
        f"{_module_release()}, and the `shoal` binary is {_binary_release()}; "
        "a module from the binary's release reads its output."
    )


def _module_release() -> str:
    try:
        return RELEASE_FILE.read_text().strip()
    except OSError:
        return "of no release"


def _binary_release() -> str:
    try:
        ran = subprocess.run([EXECUTABLE, "--version"], stdin=subprocess.DEVNULL,
                             stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    except OSError:
        return "missing"
    return ran.stdout.decode("utf-8", "replace").strip() or "of no release"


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


class _CallableGroup(types.ModuleType):
    """A group of commands that runs as a command of its own as well."""

    def __call__(self, *args: Any, **kwargs: Any) -> Any:
        return self.__dict__["__call__"](*args, **kwargs)


def callable_module(name: str) -> None:
    """Make the module `name` callable: calling it runs its `__call__`."""
    sys.modules[name].__class__ = _CallableGroup
