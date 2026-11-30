"""Fail when SQL writes a lifecycle column outside its declared transition,
or when a `state`, `status` or `phase` column of the store's schema is
declared neither as a lifecycle nor as an observation, as
`docs/design/daemon.md`, under Transactions, says.

A `shoal_store::lifecycle!` invocation declares a lifecycle column, and
`scripts/state_columns.toml` lists the observations and the lifecycle columns
whose writers have not moved to a transition yet, which the check skips. It
reads the sources `check_stored_json.py` reads. An `UPDATE`'s `SET`, an
upsert's `DO UPDATE SET` and a `REPLACE` write a column; a plain `INSERT`
starts a new row's lifecycle and is accepted."""
import re
import sqlite3
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

from affected_packages import Workspace, cargo_metadata
from check_stored_json import SCHEMA, executable, rust_literals, sources

COLUMNS = Path(__file__).with_name("state_columns.toml")
# The names of the columns that hold where a row stands.
STATE_NAMES = ("state", "status", "phase")
RULE = ("a lifecycle column changes only through its declared transition, and every "
        "`state`, `status` or `phase` column is declared as a lifecycle or an observation; "
        "docs/design/daemon.md, under Transactions, says why")

DECLARATION = re.compile(r"\blifecycle!\s*[{(\[]")
DECLARED_COLUMN = re.compile(r"\bin\s+(\w+)\s*\.\s*(\w+)\s+by\b")
RUST_COMMENT = re.compile(r"//[^\n]*|/\*.*?\*/", re.DOTALL)
UPDATE = re.compile(r"\bupdate\s+(?:or\s+\w+\s+)?(?:\w+\s*\.\s*)?(\w+)"
                    r"(?:\s+(?:as\s+)?(?!set\b)\w+)?\s+set\b", re.IGNORECASE)
INSERT = re.compile(r"\b(?:(insert\s+or\s+replace|replace)|insert(?:\s+or\s+\w+)?)\s+into\s+"
                    r"(?:\w+\s*\.\s*)?(\w+)\s*(\([^)]*\))?", re.IGNORECASE)
UPSERT_SET = re.compile(r"\bdo\s+update\s+set\b", re.IGNORECASE)
# What ends a `SET` clause, or a statement.
SET_END = re.compile(r"\b(?:from|where|returning|on\s+conflict)\b|;", re.IGNORECASE)
STATEMENT_END = re.compile(r";")


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int
    column: str
    reason: str

    def __str__(self):
        return f"{self.path}:{self.line}: `{self.column}` {self.reason}"


def named(table, column):
    """The `table.column` that SQLite reads *table* and *column* as,
    whatever their case."""
    return f"{table}.{column}".lower()


def schema_columns(schema):
    """Each `table.column` of the *schema* whose column holds where a row
    stands."""
    db = sqlite3.connect(":memory:")
    db.executescript(schema)
    tables = [name for (name,) in db.execute("SELECT name FROM sqlite_master WHERE type='table'")]
    return {named(table, column) for table in tables
            for (column,) in db.execute("SELECT name FROM pragma_table_info(?)", (table,))
            if column.lower() in STATE_NAMES}


def declarations(path, text):
    """(`table.column`, line) of each lifecycle the Rust *text* declares."""
    code = RUST_COMMENT.sub(lambda match: re.sub(r"[^\n]", " ", match.group(0)), text)
    for declaration in DECLARATION.finditer(code):
        column = DECLARED_COLUMN.search(code, declaration.end())
        if column:
            yield named(column.group(1), column.group(2)), code.count("\n", 0, column.start()) + 1


def depth_zero_pieces(text):
    """(piece, offset) of *text* split at each comma outside parentheses."""
    depth, start = 0, 0
    for at, character in enumerate(text):
        if character == "(":
            depth += 1
        elif character == ")":
            depth -= 1
        elif character == "," and depth == 0:
            yield text[start:at], start
            start = at + 1
    yield text[start:], start


def clause_end(code, start):
    """The offset in the [`executable`] *code* where the clause at *start*
    ends: at the first [`SET_END`] outside parentheses, such as a
    subquery's, or at a parenthesis that closes one opened before it."""
    depth = 0
    for match in re.finditer(r"[()]|" + SET_END.pattern, code[start:], re.IGNORECASE):
        if match.group(0) == "(":
            depth += 1
        elif match.group(0) == ")":
            depth -= 1
            if depth < 0:
                return start + match.start()
        elif depth == 0:
            return start + match.start()
    return len(code)


def assigned(code, start):
    """(column, offset) of each column the `SET` clause at *start* of the
    [`executable`] *code* assigns."""
    clause = code[start:clause_end(code, start)]
    for piece, at in depth_zero_pieces(clause):
        target = re.match(r"\s*(?:(\w+)|\(([\w\s,]*)\))\s*=(?!=)", piece)
        if not target:
            continue
        group = 1 if target.group(1) else 2
        for name in target.group(group).split(","):
            yield name.strip(), start + at + target.start(group)


def writes(sql):
    """(`table.column`, offset) of each column the *sql* writes in an
    existing row."""
    code = executable(sql)
    for update in UPDATE.finditer(code):
        for column, at in assigned(code, update.end()):
            yield named(update.group(1), column), at
    for insert in INSERT.finditer(code):
        table = insert.group(2)
        if insert.group(1):
            names = (insert.group(3) or "").strip("()").split(",")
            for name in names if insert.group(3) else STATE_NAMES:
                yield named(table, name.strip()), insert.start()
        end = STATEMENT_END.search(code, insert.end())
        # An upsert may hold a handler for each of several conflicts.
        for upsert in UPSERT_SET.finditer(code, insert.end(), end.start() if end else len(code)):
            for column, at in assigned(code, upsert.end()):
                yield named(table, column), at


def file_writes(path, text):
    """(`table.column`, line) of each column the file at *path*, which
    holds *text*, writes in an existing row."""
    def line_at(offset):
        return text.count("\n", 0, offset) + 1
    if path.endswith(".sql"):
        return [(column, line_at(at)) for column, at in writes(text)]
    return [(column, line_at(offsets[at])) for body, offsets in rust_literals(text)
            for column, at in writes(body)]


def listing_problems(listed, schema, declared):
    """Each entry of the *listed* columns, a `kind` per `table.column`, that
    names no column of the *schema*, or a column a lifecycle *declared*."""
    path = f"scripts/{COLUMNS.name}"
    found = []
    for column, kind in sorted(listed.items()):
        if column not in schema:
            found.append(Problem(path, 0, column, f"is listed as {kind}, but the schema has no "
                                 "such column holding a state: remove its entry"))
        elif column in declared:
            source, line = declared[column]
            found.append(Problem(path, 0, column, f"is listed as {kind}, but {source}:{line} "
                                 "declares it a lifecycle: remove its entry"))
    return found


def problems(root, directories, listing):
    """Every refused write and undeclared column in the packages whose
    *directories* lie under *root*, with *listing* the parsed
    `state_columns.toml`, sorted."""
    root = Path(root)
    texts = {path: (root / path).read_text() for path in sources(root, directories)}
    declared = {column: (path, line) for path, text in texts.items() if path.endswith(".rs")
                for column, line in declarations(path, text)}
    listed = {column: kind for kind in ("observations", "unconverted")
              for column in map(str.lower, listing.get(kind, []))}
    found = []
    # The schema's own package lists and declares its columns.
    if SCHEMA in texts:
        found += listing_problems(listed, schema_columns(texts[SCHEMA]), declared)
        found += [Problem(SCHEMA, 0, column, "is declared neither as a lifecycle, with "
                          "`shoal_store::lifecycle!`, nor as an observation in "
                          f"scripts/{COLUMNS.name}")
                  for column in sorted(schema_columns(texts[SCHEMA]) - declared.keys()
                                       - listed.keys())]
    found += [Problem(path, line, column, f"writes a lifecycle column outside its transition: "
                      f"call the `transition` of the lifecycle {declared[column][0]} declares")
              for path, text in texts.items() for column, line in file_writes(path, text)
              if column in declared and column not in listed]
    return sorted(found)


def main():
    metadata = cargo_metadata()
    directories = [directory for owned in Workspace.from_metadata(metadata).directories.values()
                   for directory in owned]
    found = problems(metadata["workspace_root"], directories, tomllib.loads(COLUMNS.read_text()))
    for problem in found:
        print(f"::error file={problem.path},line={problem.line}::{problem}; {RULE}",
              file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
