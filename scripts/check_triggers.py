"""Fail when a trigger of a generated schema does more than call the
journal's functions."""
import re
import sqlite3
import sys
from dataclasses import dataclass
from pathlib import Path

from check_stored_json import executable

SCHEMAS = "crates/*/src/migrations/schema.sql"
RULE = ("a trigger only records events through the journal's functions; the Rust "
        "operation of the table's owner makes every other effect of a change, as "
        "docs/design/daemon.md, under Journal, says")
BODY = re.compile(r"\bbegin\b(?P<body>.*)\bend\s*$", re.IGNORECASE | re.DOTALL)
JOURNAL_CALL = re.compile(r"\s*select\s+journal_\w+\s*\((?P<end>)", re.IGNORECASE)


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int
    trigger: str

    def __str__(self):
        return f"{self.path}:{self.line}: trigger `{self.trigger}` does more than call the journal"


def triggers(schema):
    db = sqlite3.connect(":memory:")
    db.executescript(schema)
    return db.execute("SELECT name, sql FROM sqlite_master WHERE type='trigger' ORDER BY name")


def statements(body):
    depth, start = 0, 0
    for match in re.finditer(r"[();]", body):
        mark = match.group(0)
        depth += {"(": 1, ")": -1}.get(mark, 0)
        if mark == ";" and depth == 0:
            yield body[start:match.start()]
            start = match.end()
    if body[start:].strip():
        yield body[start:]


def records_only(statement):
    """Whether the *statement* only selects one journal call, from whatever
    rows the rest of it reads."""
    call = JOURNAL_CALL.match(statement)
    if not call:
        return False
    depth = 1
    for match in re.finditer(r"[()]", statement[call.end("end"):]):
        depth += 1 if match.group(0) == "(" else -1
        if depth == 0:
            rest = statement[call.end("end") + match.end():]
            return re.match(r"\s*(?:$|from\b|where\b)", rest, re.IGNORECASE) is not None
    return False


def trigger_problem(path, schema, name, sql):
    body = BODY.search(executable(sql))
    if body and all(records_only(statement) for statement in statements(body.group("body"))):
        return None
    start = schema.find(sql)
    return Problem(path, schema.count("\n", 0, start) + 1 if start >= 0 else 0, name)


def problems(root):
    found = []
    for path in sorted(Path(root).glob(SCHEMAS)):
        schema = path.read_text()
        relative = path.relative_to(root).as_posix()
        for name, sql in triggers(schema):
            problem = trigger_problem(relative, schema, name, sql)
            if problem:
                found.append(problem)
    return sorted(found)


def main():
    found = problems(Path(__file__).resolve().parent.parent)
    for problem in found:
        print(f"::error file={problem.path},line={problem.line}::{problem}; {RULE}",
              file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
