"""Fail when a column of a generated schema is neither a record nor one that
SQL enforces."""
import os
import re
import sqlite3
import subprocess
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

from affected_packages import Workspace, cargo_metadata
from check_stored_json import call_end, executable, is_schema, sources
from check_transitions import COLUMNS as STATE_COLUMNS, declarations, named

TYPED = Path(__file__).with_name("typed_columns.toml")
# A column declared through shoal-store's `table_reference` or a
# `TableReference`, as its table and its column.
TABLE_REFERENCE = re.compile(
    r'\btable_reference\(\s*"(\w+)"\s*,\s*"(\w+)"'
    r'|\bTableReference\s*\{\s*table:\s*"(\w+)"\s*,\s*column:\s*"(\w+)"')
LISTING = f"scripts/{TYPED.name}"
RULE = ("a typed column is a key, a foreign key, a lifecycle or observation, or part of "
        "a `UNIQUE`, `CHECK` or index, and every other value lives in its table's record; "
        "docs/design/daemon.md, under Stored JSON, says why")

CHECK = re.compile(r"\bcheck\s*\(", re.IGNORECASE)
INDEX_ON = re.compile(r"\bon\s+(?:\w+\s*\.\s*)?\w+\s*\(", re.IGNORECASE)
NAME = re.compile(r"\b([A-Za-z_]\w*)\b(?!\s*\()")
TABLE = re.compile(r"\bcreate\s+table\s+(?:if\s+not\s+exists\s+)?[\"`\[]?(\w+)", re.IGNORECASE)


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int
    column: str
    reason: str

    def __str__(self):
        return f"{self.path}:{self.line}: `{self.column}` {self.reason}"


def loaded(schema):
    db = sqlite3.connect(":memory:")
    db.executescript(schema)
    return db


def table_columns(db):
    tables = [name for (name,) in db.execute(
        "SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%'")]
    return {table.lower(): {column.lower() for (column,) in db.execute(
        "SELECT name FROM pragma_table_info(?)", (table,))} for table in tables}


def names_in(sql, columns):
    return {name.lower() for name in NAME.findall(executable(sql))} & columns


def checked(table_sql, columns):
    code = executable(table_sql)
    found = set()
    for check in CHECK.finditer(code):
        found |= names_in(code[check.end():call_end(code, check.end())], columns)
    return found


def keyed(db, table, columns):
    """An index names the columns it keys on and those its condition reads."""
    found = {column.lower() for (column,) in db.execute(
        "SELECT name FROM pragma_table_info(?) WHERE pk > 0", (table,))}
    found |= {column.lower() for (column,) in db.execute(
        'SELECT "from" FROM pragma_foreign_key_list(?)', (table,))}
    for index, sql in db.execute(
            "SELECT il.name, s.sql FROM pragma_index_list(?) AS il "
            "LEFT JOIN sqlite_schema AS s ON s.type='index' AND s.name=il.name", (table,)):
        found |= {column.lower() for (column,) in db.execute(
            "SELECT name FROM pragma_index_info(?) WHERE name IS NOT NULL", (index,))}
        on = INDEX_ON.search(executable(sql)) if sql else None
        if on:
            found |= names_in(sql[on.start():], columns)
    return found & columns


def enforced(db, tables):
    sql = {table.lower(): text for table, text in db.execute(
        "SELECT name, sql FROM sqlite_schema WHERE type='table'")}
    return {named(table, column) for table, columns in tables.items()
            for column in keyed(db, table, columns) | checked(sql[table], columns)}


def references(text):
    return {named(match.group(1) or match.group(3), match.group(2) or match.group(4))
            for match in TABLE_REFERENCE.finditer(text)}


def declared_references(root, directories):
    """The references the schemas declare in `src/migrations.rs`, which the
    sources leave out with the migrations."""
    found = set()
    for directory in sorted(set(directories)):
        declaration = Path(root) / directory / "src/migrations.rs"
        if declaration.is_file():
            found |= references(declaration.read_text())
    return found


def table_lines(schema):
    return {match.group(1).lower(): schema.count("\n", 0, match.start()) + 1
            for match in TABLE.finditer(executable(schema))}


def listed_columns(listing):
    return {named(table, column) for table, columns in listing.get("columns", {}).items()
            for column in columns}


def schema_problems(path, schema, accepted, listed):
    """(problems, columns) of the *schema* at *path*: each column that no key,
    index or `CHECK` names outside the *accepted* and *listed* ones, and the
    `table.column` of each column it holds."""
    db = loaded(schema)
    tables = table_columns(db)
    columns = {named(table, column) for table, names in tables.items() for column in names}
    lines = table_lines(schema)
    passing = enforced(db, tables) | accepted
    found = [Problem(path, lines.get(column.split(".")[0], 0), column,
                     f"is a typed column SQL does not enforce: keep it in the table's record, "
                     f"since {LISTING} lists only the columns that break the rule today")
             for column in sorted(columns - passing - listed)]
    return found, columns, columns & passing


def listing_problems(listed, columns, passing, base):
    found = []
    for column in sorted(listed):
        if column not in columns:
            found.append(Problem(LISTING, 0, column, "names no column of the schemas: "
                                 "remove its entry"))
        elif column in passing:
            found.append(Problem(LISTING, 0, column, "is a column SQL enforces: remove its entry"))
        elif base is not None and column not in base:
            found.append(Problem(LISTING, 0, column, "is new to the list, which only shrinks: "
                                 "keep the value in the table's record"))
    return found


def problems(root, directories, listing, observations, base=None):
    root = Path(root)
    texts = {path: (root / path).read_text() for path in sources(root, directories)}
    accepted = {column for path, text in texts.items() if path.endswith(".rs")
                for column, _ in declarations(path, text)}
    accepted |= declared_references(root, directories)
    accepted |= set(map(str.lower, observations.get("observations", [])))
    listed = listed_columns(listing)
    found, columns, passing = [], set(), set()
    for path, text in sorted(texts.items()):
        if is_schema(path):
            refused, held, enforcing = schema_problems(path, text, accepted, listed)
            found += refused
            columns |= held
            passing |= enforcing
    if columns:
        found += listing_problems(listed, columns, passing,
                                  None if base is None else listed_columns(base))
    return sorted(found)


def base_listing():
    """The list as a PR's base holds it, or `None` outside a PR, or where the
    base's history or the list is missing."""
    base = os.environ.get("PR_BASE")
    if not base:
        return None
    shown = subprocess.run(["git", "show", f"{base}:{LISTING}"], capture_output=True, text=True)
    return tomllib.loads(shown.stdout) if shown.returncode == 0 else None


def main():
    metadata = cargo_metadata()
    directories = [directory for owned in Workspace.from_metadata(metadata).directories.values()
                   for directory in owned]
    found = problems(metadata["workspace_root"], directories, tomllib.loads(TYPED.read_text()),
                     tomllib.loads(STATE_COLUMNS.read_text()), base_listing())
    for problem in found:
        print(f"::error file={problem.path},line={problem.line}::{problem}; {RULE}",
              file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
