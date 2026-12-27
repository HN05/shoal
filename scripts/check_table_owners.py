"""Fail when SQL names a table outside the crate that owns it and the crate
that declares its schema, or when `scripts/table_owners.toml` does not name
the owner of each table of the generated schemas once."""
import re
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

from affected_packages import Workspace, cargo_metadata
from production_sources import SOURCE_DIRECTORIES, sources
from rust_source import blank, rust_literals

OWNERS = Path(__file__).with_name("table_owners.toml")
LISTING = f"scripts/{OWNERS.name}"
GENERATED = "src/migrations/schema.sql"
CREATED = re.compile(r'^CREATE TABLE (?:IF NOT EXISTS )?"?(\w+)"?', re.MULTILINE)
# SQL in this repository writes its keywords in upper case.
NAMED = re.compile(r'\b(?:FROM|JOIN|INTO|UPDATE|TABLE|ON|REFERENCES)\s+'
                   r'(?:IF\s+(?:NOT\s+)?EXISTS\s+)?(?:(?:main|temp)\.)?"?(\w+)')
SQL_COMMENT = re.compile(r"--[^\n]*")
RULE = "AGENTS.md states the rule under Storage"


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int
    table: str
    reason: str

    def __str__(self):
        return f"{self.path}:{self.line}: `{self.table}` {self.reason}"


def declared_tables(root, directories):
    """{table: crate} of each table of each crate's generated schema."""
    declared = {}
    for crate, owned in directories.items():
        for directory in owned:
            schema = Path(root) / directory / GENERATED
            if directory not in SOURCE_DIRECTORIES and schema.is_file():
                declared.update((table, crate) for table in CREATED.findall(schema.read_text()))
    return declared


def sql_texts(root, directories):
    """(path, text, literals) of each Rust source and its string literals,
    as `rust_literals` gives them, and of each SQL file below a crate's
    `src/`, whose whole text outside comments is SQL. The migration samples
    below `tests/` hold the floor release's rows of any table, so they stay
    out."""
    every = [directory for owned in directories.values() for directory in owned]
    for path in sources(root, every):
        text = (Path(root) / path).read_text()
        yield path, text, rust_literals(text)
    for directory in sorted(set(every) - set(SOURCE_DIRECTORIES)):
        for file in sorted((Path(root) / directory / "src").rglob("*.sql")):
            text = SQL_COMMENT.sub(lambda comment: blank(comment.group(0)), file.read_text())
            yield file.relative_to(root).as_posix(), text, [(text, range(len(text)))]


def named_tables(text, literals, tables):
    """(line, table) of each of *tables* that SQL in *literals*, found in
    *text*, names."""
    for literal, offsets in literals:
        for named in NAMED.finditer(literal):
            if named.group(1) in tables:
                yield text.count("\n", 0, offsets[named.start()]) + 1, named.group(1)


def problems(root, directories, owners):
    """Each table that SQL names outside its owner and the crate that
    declares its schema, and each mistake in *owners*."""
    declared = declared_tables(root, directories)
    return sorted(misplaced_sql(root, directories, owners, declared)
                  + listing_problems(directories, owners, declared))


def misplaced_sql(root, directories, owners, declared):
    """Each table of *declared*, {table: crate}, that SQL names outside its
    owner and that crate."""
    workspace = Workspace(directories, build_dependents={}, dev_dependents={})
    found = []
    for path, text, literals in sql_texts(root, directories):
        crate = workspace.owner(path)
        for line, table in named_tables(text, literals, declared):
            owner = owners.get(table, declared[table])
            if crate not in (owner, declared[table]):
                found.append(Problem(path, line, table,
                                     f"is named in {crate}'s SQL, but {owner} owns it: go "
                                     f"through {owner}'s operations, or in a test through "
                                     "shoal-store's test support"))
    return found


def listing_problems(directories, owners, declared):
    """Each table of *declared* that *owners* does not name, and each it
    names that no schema declares or whose owner is no crate."""
    return ([Problem(f"{directories[crate][0]}{GENERATED}", 0, table,
                     "has no owner: name the crate that owns its records under [tables] "
                     f"in {LISTING}")
             for table, crate in sorted(declared.items()) if table not in owners]
            + [Problem(LISTING, 0, table, "is listed under [tables], but no generated "
                       "schema declares it: remove its entry")
               for table in sorted(owners) if table not in declared]
            + [Problem(LISTING, 0, table, f"is owned by {owner}, which is no crate of the "
                       "workspace: name the crate that owns its records")
               for table, owner in sorted(owners.items()) if owner not in directories])


def main():
    metadata = cargo_metadata()
    directories = Workspace.from_metadata(metadata).directories
    owners = tomllib.loads(OWNERS.read_text())["tables"]
    found = problems(metadata["workspace_root"], directories, owners)
    for problem in found:
        print(f"::error file={problem.path},line={problem.line}::{problem}; {RULE}",
              file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
