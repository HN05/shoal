"""Fail when the scheduling code that starts work by measurements holds a
number without a stated reason. Memory, CPU and the length of builds have to
come from the machine, so a fixed number there is a safety limit, a bound on
what is stored or the unit of a measurement."""
import re
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

from check_process_globals import without_test_items
from production_sources import production_texts
from rust_source import code

ALLOWED = Path(__file__).with_name("scheduling_constants.toml")
LISTING = f"scripts/{ALLOWED.name}"
DIRECTORIES = ("crates/shoal-schedule/src/feedback/",)
ROOTS = ("crates/shoal-schedule/src/feedback.rs",)

# An array type or value holds a `;` of its own.
CONSTANT = re.compile(r"\b(?:const|static)\s+(?P<name>[A-Z]\w*)\s*:"
                      r"(?:\[[^\]=]*\]|[^=;\[])*=(?:\[[^\]]*\]|[^;\[])*;")
# Nothing, one and the ends of a share say no size of anything.
NUMBER = re.compile(r"(?<![\w.])(?:(?P<based>0x[\da-fA-F_]+?|0o[0-7_]+|0b[01_]+)"
                    r"|(?P<number>\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?[\d_]+)?))"
                    r"_?(?:[iuf](?:\d+|size))?\b")
PLAIN = {0.0, 1.0}


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int
    reason: str

    def __str__(self):
        return f"{self.path}:{self.line}: {self.reason}"


def value(match):
    if based := match.group("based"):
        return int(based.replace("_", ""), 0)
    return float(match.group("number").replace("_", ""))


def numbers(path, text):
    """{key: line} of each constant of the Rust *text*, and the problems of
    the numbers written outside one."""
    stripped = without_test_items(text, code(text))
    constants = {}

    def line(at):
        return stripped.count("\n", 0, at) + 1

    def forget(match):
        constants[f"{path} {match.group('name')}"] = line(match.start())
        return re.sub(r"[^\n]", " ", match.group())

    rest = CONSTANT.sub(forget, stripped)
    literals = [Problem(path, line(match.start()),
                        f"`{match.group()}` has no name: make it a constant and list its reason, "
                        "or measure it")
                for match in NUMBER.finditer(rest)
                if value(match) not in PLAIN]
    return constants, literals


def problems(texts, listing):
    """What the Rust files *texts*, by path, hold that *listing* gives no
    reason for, and what it lists that they do not hold."""
    reasons = listing.get("constants", {})
    found, held = [], {}
    for path, text in texts.items():
        constants, literals = numbers(path, text)
        held |= constants
        found += literals
    found += [Problem(key.split(" ")[0], line,
                      f"`{key.split(' ')[1]}` states no reason in {LISTING}: measure it, or say "
                      "which limit, bound or unit it is")
              for key, line in held.items() if not reasons.get(key, "").strip()]
    found += [Problem(LISTING, 0, f"`{key}` is listed, but the code has no such constant: remove "
                      "its entry")
              for key in reasons if key not in held]
    return sorted(set(found))


def scheduling_texts(root):
    texts = production_texts(root, ("crates/shoal-schedule/",))
    return {path: text for path, text in texts.items()
            if path in ROOTS or path.startswith(DIRECTORIES)}


def main():
    root = Path(__file__).resolve().parent.parent
    texts = scheduling_texts(root)
    if not texts:
        print(f"::error::{Path(__file__).name} found no scheduling code to check", file=sys.stderr)
        sys.exit(1)
    found = problems(texts, tomllib.loads(ALLOWED.read_text()))
    for problem in found:
        print(f"::error file={problem.path},line={problem.line}::{problem}", file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
