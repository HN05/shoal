"""Properties of reading JSON into the package's types, over documents a
seeded generator builds for every class of `shoal.types`: each reads back,
and an unknown field or a field of another kind is refused."""
import dataclasses
import random
import sys
import typing
import unittest
from pathlib import Path
from typing import Any, Union

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from shoal import _runtime, types  # noqa: E402

SEED = 2765
CASES = 3
# Below this depth, a type takes its smallest value, so recursive types end.
DEPTH = 4
SCALARS = (str, int, float, bool)

CLASSES = sorted((kind for kind in vars(types).values()
                  if isinstance(kind, type) and dataclasses.is_dataclass(kind)),
                 key=lambda kind: kind.__name__)


def generate(kind: Any, rng: random.Random, depth: int = 0) -> Any:
    """A JSON document that reads as `kind`."""
    shallow = depth >= DEPTH
    if kind is Any:
        return rng.choice([None, 1, "any", [True]])
    if kind is type(None):
        return None
    if kind is bool:
        return rng.random() < 0.5
    if kind is int:
        return rng.randrange(-5, 1000)
    if kind is float:
        return rng.choice([0.5, 3, -2.25])
    if kind is str:
        return rng.choice(["", "x", "s12", "ünï"])
    origin, arguments = typing.get_origin(kind), typing.get_args(kind)
    if origin is Union:
        members = [each for each in arguments if each is not type(None)]
        if type(None) in arguments and (shallow or rng.random() < 0.3):
            return None
        return generate(rng.choice(members), rng, depth + 1)
    if origin is typing.Literal:
        return rng.choice(arguments)
    if origin is list:
        count = 0 if shallow else rng.randrange(3)
        return [generate(arguments[0], rng, depth + 1) for _ in range(count)]
    if origin is tuple:
        return [generate(each, rng, depth + 1) for each in arguments]
    if origin is dict:
        count = 0 if shallow else rng.randrange(3)
        return {f"k{index}": generate(arguments[1], rng, depth + 1) for index in range(count)}
    if dataclasses.is_dataclass(kind):
        return generate_object(kind, rng, depth)
    raise TypeError(f"no document for {kind!r}")


def generate_object(kind: type, rng: random.Random, depth: int) -> dict:
    document = {}
    for field in _runtime._fields(kind):
        optional = field.absent is not _runtime._REQUIRED
        if optional and (depth >= DEPTH or rng.random() < 0.4):
            continue
        document[field.json] = generate(field.kind, rng, depth + 1)
    return document


def scalar(kind: Any) -> bool:
    """Whether `kind` takes only a scalar, or else nothing."""
    members = typing.get_args(kind) if typing.get_origin(kind) is Union else (kind,)
    return all(each in SCALARS or each is type(None) for each in members)


class Reading(unittest.TestCase):
    def documents(self, kind):
        rng = random.Random(f"{SEED}:{kind.__name__}")
        return [generate(kind, rng) for _ in range(CASES)]

    def test_every_generated_document_reads_back(self):
        for kind in CLASSES:
            for document in self.documents(kind):
                with self.subTest(kind=kind.__name__, document=document):
                    _runtime.parse(kind, document)

    def test_an_unknown_field_is_refused(self):
        for kind in CLASSES:
            document = dict(self.documents(kind)[0], unknown_field=1)
            with self.subTest(kind=kind.__name__):
                with self.assertRaises(_runtime._Mismatch):
                    _runtime.parse(kind, document)

    def test_a_scalar_field_of_another_kind_is_refused(self):
        for kind in CLASSES:
            document = self.documents(kind)[0]
            fields = [field for field in _runtime._fields(kind)
                      if field.json in document and scalar(field.kind)]
            for field in fields:
                broken = dict(document, **{field.json: [1]})
                with self.subTest(kind=kind.__name__, field=field.json):
                    with self.assertRaises(_runtime._Mismatch):
                        _runtime.parse(kind, broken)


if __name__ == "__main__":
    unittest.main()
