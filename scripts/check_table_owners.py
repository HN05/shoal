"""Fail when SQL writes a store table from a crate other than its owner, or
when `scripts/table_owners.toml` does not name every table of the schema
once, as `docs/design/daemon.md`, under Table owners, says.

It reads the sources `check_stored_json.py` reads, but only production code:
it skips test files and directories, and the modules a `#[cfg]` compiles only
for tests or test support. An `INSERT`, `REPLACE`, upsert, `UPDATE` or
`DELETE` writes the table it names, and a `shoal_store::lifecycle!`
declaration the table its transition moves. Each counts against the crate
whose directory holds the file. A trigger of the schema counts as code of the
crate that owns the table it fires on. The listing's exceptions accept a
crate's writes to a table, or a trigger's writes, that break the rule today,
and each must still match one."""
import re
import sqlite3
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

from affected_packages import Workspace, cargo_metadata
from check_stored_json import SCHEMA, executable, rust_literals, sources
from check_transitions import declarations

OWNERS = Path(__file__).with_name("table_owners.toml")
LISTING = f"scripts/{OWNERS.name}"
RULE = ("one crate writes each store table, its triggers included, and other crates "
        "change it through that crate's operations; docs/design/daemon.md, under "
        "Table owners, says why")

WRITE = re.compile(
    r"\b(?:insert\s+(?:or\s+\w+\s+)?into|replace\s+into|delete\s+from)\s+(?:\w+\s*\.\s*)?(\w+)"
    r"|\bupdate\s+(?:or\s+\w+\s+)?(?:\w+\s*\.\s*)?(\w+)(?:\s+(?:as\s+)?(?!set\b)\w+)?\s+set\b",
    re.IGNORECASE)
# A file or directory that holds only test code, by its name without `.rs`.
TEST_NAMES = ("tests", "stand_in", "test_support")
# A `#[cfg]` that compiles what follows only for tests or test support, then
# the module it applies to, with any other attributes between: group `name`
# is the module's name and `body` marks an inline module.
TEST_ONLY = (r"test|all\(\s*test\b[^\]]*\)|any\(\s*test\s*,\s*feature\s*=\s*\"test-support\"\s*\)"
             r"|feature\s*=\s*\"test-support\"")
TEST_MODULE = re.compile(
    r"#\[cfg\(\s*(?:" + TEST_ONLY + r")\s*\)\]\s*(?:#\[[^\]]*\]\s*)*"
    r"(?:pub(?:\([\w:\s]+\))?\s+)?mod\s+(?P<name>\w+)\s*(?:;|(?P<body>\{))")
RUST_COMMENT = re.compile(r"//[^\n]*|/\*.*?\*/", re.DOTALL)


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int
    subject: str
    reason: str

    def __str__(self):
        return f"{self.path}:{self.line}: `{self.subject}` {self.reason}"


@dataclass(frozen=True)
class Write:
    """A write of *table* at *path*:*line* by *writer*, a crate or a trigger,
    in code of the crate *code_of*, or None when no crate owns that code."""
    writer: str
    code_of: str | None
    table: str
    path: str
    line: int
    trigger: bool = False


def blank(text):
    """*text* with everything but its line breaks as spaces."""
    return re.sub(r"[^\n]", " ", text)


def writes(sql):
    """(table, offset) of each table the *sql* writes, by the name it uses."""
    for match in WRITE.finditer(executable(sql)):
        group = 1 if match.group(1) else 2
        yield match.group(group).lower(), match.start(group)


def file_writes(path, text):
    """(table, line) of each table the file at *path*, which holds *text*,
    writes."""
    def line_at(offset):
        return text.count("\n", 0, offset) + 1
    if path.endswith(".sql"):
        return [(table, line_at(at)) for table, at in writes(text)]
    literals = [(table, line_at(offsets[at])) for body, offsets in rust_literals(text)
                for table, at in writes(body)]
    return literals + [(column.split(".")[0], line) for column, line in declarations(path, text)]


def schema_objects(schema):
    """The tables of the *schema*, and (name, table, sql) of each trigger."""
    db = sqlite3.connect(":memory:")
    db.executescript(schema)
    tables = {name.lower() for (name,) in db.execute(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite\\_%' "
        "ESCAPE '\\'")}
    triggers = [(name, table.lower(), sql) for name, table, sql in db.execute(
        "SELECT name, tbl_name, sql FROM sqlite_master WHERE type='trigger' ORDER BY name")]
    return tables, triggers


def trigger_writes(schema, triggers):
    """((trigger, table it fires on), table, line) of each table the
    *triggers* of the *schema* text write."""
    for name, fired_on, sql in triggers:
        start = schema.find(sql)
        first = schema.count("\n", 0, start) + 1 if start >= 0 else 0
        for table, at in writes(sql):
            yield (name, fired_on), table, first + sql.count("\n", 0, at)


def test_modules(path, text):
    """The paths, relative to the workspace root, of the module files that
    the Rust file at *path*, which holds *text*, compiles only for tests, and
    *text* with its inline test modules blanked."""
    code = RUST_COMMENT.sub(lambda match: blank(match.group(0)), text)
    file = Path(path)
    directory = file.parent if file.name in ("lib.rs", "main.rs", "mod.rs") else (
        file.parent / file.stem)
    modules = []
    for module in TEST_MODULE.finditer(code):
        if module.group("body"):
            end = block_end(code, module.end("body"))
            text = text[:module.start()] + blank(text[module.start():end]) + text[end:]
        else:
            modules.append((directory / module.group("name")).as_posix())
    return modules, text


def block_end(code, at):
    """The offset past the brace that closes the one that ends at *at*."""
    depth = 1
    for brace in re.finditer(r"[{}]", code[at:]):
        depth += 1 if brace.group(0) == "{" else -1
        if depth == 0:
            return at + brace.end()
    return len(code)


def in_test_code(path, modules):
    """Whether *path* is test code: by its name, or below one of the test
    *modules* (paths without `.rs`)."""
    parts = Path(path).with_suffix("").parts
    stem = Path(path).with_suffix("").as_posix()
    return any(part in TEST_NAMES for part in parts) or any(
        stem == module or stem.startswith(module + "/") for module in modules)


def production_texts(root, directories):
    """{path: text} of each production source in the packages whose
    *directories* lie under *root*, with inline test modules blanked."""
    root = Path(root)
    texts, modules = {}, []
    for path in sources(root, directories):
        if in_test_code(path, ()):
            continue
        text = (root / path).read_text()
        if path.endswith(".rs"):
            found, text = test_modules(path, text)
            modules += found
        texts[path] = text
    return {path: text for path, text in texts.items() if not in_test_code(path, modules)}


def listing_problems(listing, tables, crates):
    """Each table of the schema's *tables* the *listing* names no or several
    times, each listed table the schema lacks, and each listed owner that is
    not one of the *crates*; with {table: owner}."""
    owners, found = {}, []
    for crate, owned in sorted(listing.get("owners", {}).items()):
        if crate not in crates:
            found.append(Problem(LISTING, 0, crate, "owns tables, but is no crate of the "
                                 "workspace: list its tables under their crate"))
        for table in map(str.lower, owned):
            if table in owners:
                found.append(Problem(LISTING, 0, table, f"is listed under both {owners[table]} "
                                     f"and {crate}: list it under its one owner"))
            elif table not in tables:
                found.append(Problem(LISTING, 0, table, "is listed, but the schema has no such "
                                     "table: remove its entry"))
            owners.setdefault(table, crate)
    found += [Problem(SCHEMA, 0, table, f"has no owner: list it under its crate in {LISTING}")
              for table in sorted(tables - owners.keys())]
    return found, owners


def crate_writes(workspace, texts):
    """Each write of the production *texts* outside the schema."""
    return [Write(workspace.owner(path), workspace.owner(path), table, path, line)
            for path, text in sorted(texts.items()) if path != SCHEMA
            for table, line in file_writes(path, text)]


def schema_writes(schema, triggers, owners):
    """Each write of the *triggers* of the *schema* text, as code of the
    crate that *owners* says owns the table each fires on."""
    return [Write(name, owners.get(fired_on), table, SCHEMA, line, trigger=True)
            for (name, fired_on), table, line in trigger_writes(schema, triggers)]


def violations(found, owners):
    """The *found* writes of a table that a crate other than their code's
    *owners* own."""
    return [write for write in found if write.code_of is not None
            and write.table in owners and owners[write.table] != write.code_of]


def excepted(write, exceptions):
    """Whether the *exceptions* of the listing accept the *write*."""
    if write.trigger:
        return write.writer in exceptions.get("triggers", [])
    return write.table in map(str.lower, exceptions.get("crates", {}).get(write.writer, []))


def refused(write, owners):
    writer = f"trigger `{write.writer}` of {write.code_of}" if write.trigger else write.writer
    return Problem(write.path, write.line, write.table,
                   f"is written by {writer}, but {owners[write.table]} owns it: change it "
                   f"through an operation of {owners[write.table]}")


def stale_exceptions(exceptions, broken):
    """Each entry of the listing's *exceptions* that none of the *broken*
    writes matches."""
    crates = {(write.writer, write.table) for write in broken if not write.trigger}
    triggers = {write.writer for write in broken if write.trigger}
    found = [Problem(LISTING, 0, f"{crate}: {table}", "is listed as an exception, but the "
                     "crate writes no such table of another owner: remove its entry")
             for crate, written in sorted(exceptions.get("crates", {}).items())
             for table in sorted(map(str.lower, written)) if (crate, table) not in crates]
    found += [Problem(LISTING, 0, trigger, "is listed as an exception, but no such trigger "
                      "writes another owner's table: remove its entry")
              for trigger in sorted(exceptions.get("triggers", [])) if trigger not in triggers]
    return found


def problems(root, directories, listing):
    """Every refused write, listing mistake and stale exception in the
    packages whose *directories*, a {crate: directories} map, lie under
    *root*, sorted."""
    every = [directory for owned in directories.values() for directory in owned]
    texts = production_texts(root, every)
    schema = (Path(root) / SCHEMA).read_text()
    tables, triggers = schema_objects(schema)
    found, owners = listing_problems(listing, tables, set(directories))
    exceptions = listing.get("exceptions", {})
    broken = violations(crate_writes(Workspace(directories, {}), texts)
                        + schema_writes(schema, triggers, owners), owners)
    found += [refused(write, owners) for write in broken if not excepted(write, exceptions)]
    found += stale_exceptions(exceptions, broken)
    return sorted(found)


def main():
    metadata = cargo_metadata()
    directories = Workspace.from_metadata(metadata).directories
    found = problems(metadata["workspace_root"], directories,
                     tomllib.loads(OWNERS.read_text()))
    for problem in found:
        print(f"::error file={problem.path},line={problem.line}::{problem}; {RULE}",
              file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
