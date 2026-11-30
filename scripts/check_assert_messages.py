"""Fail when an `assert!` whose condition calls `.contains(` passes no
message, as AGENTS.md, under What a test asserts, says: its failure would
show the expression without the text it searched.

It reads the Rust files under each package's `src/` and `tests/`, outside
their comments and string literals."""
import re
import sys
from dataclasses import dataclass
from pathlib import Path

from affected_packages import Workspace, cargo_metadata

SOURCE_DIRECTORIES = ("src/", "tests/")

REASON = ("searches text without showing it: pass the text as the message, "
          "or `printed(…)` for a command's output")
# `debug_assert!` and the other macros that end in `assert!` have a word
# character before it.
ASSERT = re.compile(r"\bassert!\s*[(\[{]")
CONTAINS = re.compile(r"\.\s*contains\s*\(")
# A comma that ends the condition, where the message's format string follows.
MESSAGE = re.compile(r",\s*\"")
CLOSING = {"(": ")", "[": "]", "{": "}"}
# A line comment, the start of a block comment, a string literal, or a
# character literal. A lifetime such as `'a` has no closing quote.
RUST_TOKEN = re.compile(
    r"//[^\n]*|(?P<block>/\*)"
    r"|(?<!\w)(?P<string>[bc]?r(?P<hashes>#*)\".*?\"(?P=hashes)"
    r"|[bc]?\"(?:\\.|[^\"\\])*\")"
    r"|'(?:\\u\{[0-9a-fA-F_]+\}|\\x[0-9a-fA-F]{2}|\\.|[^'\\\n])'",
    re.DOTALL)


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int

    def __str__(self):
        return f"{self.path}:{self.line}: `assert!` over `.contains(` {REASON}"


def blank(text):
    """*text* with everything but its line breaks as spaces, so that offsets
    and line numbers stay."""
    return re.sub(r"[^\n]", " ", text)


def code(source):
    """Rust *source* with its comments blanked and each string literal left
    as an empty `""` of the same length, keeping offsets and line numbers."""
    parts, at = [], 0
    while token := RUST_TOKEN.search(source, at):
        parts.append(source[at:token.start()])
        end = block_comment_end(source, token.end()) if token.group("block") else token.end()
        text = source[token.start():end]
        parts.append('"' + blank(text[1:-1]) + '"' if token.group("string") else blank(text))
        at = end
    parts.append(source[at:])
    return "".join(parts)


def block_comment_end(source, at):
    """The offset past the end of the Rust block comment whose `/*` ends
    at *at*; Rust nests block comments."""
    depth = 1
    for mark in re.finditer(r"/\*|\*/", source[at:]):
        depth += 1 if mark.group(0) == "/*" else -1
        if depth == 0:
            return at + mark.end()
    return len(source)


def arguments(text, start):
    """(top, whole) of the arguments of the macro call in the [`code`] *text*
    whose opening bracket ends at *start*: *whole* is their text, and *top*
    the same with each nested bracket's contents blanked, so that what
    remains is their top level."""
    closing = [CLOSING[text[start - 1]]]
    top = []
    for at in range(start, len(text)):
        character = text[at]
        if character in CLOSING:
            closing.append(CLOSING[character])
        elif closing and character == closing[-1]:
            closing.pop()
            if not closing:
                return "".join(top), text[start:at]
        top.append(character if len(closing) == 1 else " ")
    return "".join(top), text[start:]


def file_problems(path, source):
    """Each `assert!` over `.contains(` without a message in the file at
    *path*, which holds *source*."""
    text = code(source)
    found = []
    for call in ASSERT.finditer(text):
        top, whole = arguments(text, call.end())
        if CONTAINS.search(whole) and not MESSAGE.search(top):
            found.append(Problem(path, text.count("\n", 0, call.start()) + 1))
    return found


def sources(root, directories):
    """The workspace-relative path of each Rust file in `src/` and `tests/`
    of the package *directories* under *root*."""
    root = Path(root)
    for directory in sorted(set(directories)):
        roots = (directory,) if directory in SOURCE_DIRECTORIES else (
            directory + source for source in SOURCE_DIRECTORIES)
        for source_root in roots:
            for path in sorted((root / source_root).rglob("*.rs")):
                if path.is_file():
                    yield path.relative_to(root).as_posix()


def problems(root, directories):
    """Every `assert!` without a message in the packages whose *directories*
    lie under *root*, sorted."""
    return sorted(problem for path in sources(root, directories)
                  for problem in file_problems(path, (Path(root) / path).read_text()))


def main():
    metadata = cargo_metadata()
    directories = [directory for owned in Workspace.from_metadata(metadata).directories.values()
                   for directory in owned]
    found = problems(metadata["workspace_root"], directories)
    for problem in found:
        print(f"::error file={problem.path},line={problem.line}::{problem}", file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
