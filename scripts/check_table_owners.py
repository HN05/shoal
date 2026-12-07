"""Fail when SQL writes a store table from a crate other than its owner, or
when `scripts/table_owners.toml` does not name every table of the schemas
once, as `docs/design/daemon.md`, under Table owners, says.

It reads the sources `check_stored_json.py` reads, but only production code:
it skips test files and directories, and the modules a `#[cfg]` compiles only
for tests or test support. An `INSERT`, `REPLACE`, upsert, `UPDATE` or
`DELETE` writes the table it names, and a `shoal_store::lifecycle!`
declaration the table its transition moves. Each counts against the crate
whose directory holds the file. A trigger writes no table, as
`check_triggers.py` checks. The listing's exceptions accept a crate's writes
to a table that break the rule today, and each must still match one.

It also fails when a crate makes the writer of a core record kind that
another crate owns, which `stored_record!` declares with `writer = pub
Writer;` and the listing's `[writers]` names. The owner's code, tests
included, makes it, and so do `shoal-store`'s test-support seeds, through
which other crates' tests record such kinds."""
import re
import sqlite3
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

from affected_packages import Workspace, cargo_metadata
from check_stored_json import executable, is_schema, rust_literals, sources
from check_transitions import declarations

OWNERS = Path(__file__).with_name("table_owners.toml")
LISTING = f"scripts/{OWNERS.name}"
RULE = ("one crate writes each store table, and other crates change it through that "
        "crate's operations; docs/design/daemon.md, under Table owners, says why")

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
# A core record kind's writer that any crate can make, by its name.
PUBLIC_WRITER = re.compile(r"\bwriter\s*=\s*pub\s+(\w+)\s*;")
# Where the seeds live that record such kinds for other crates' tests.
SEEDS = "crates/shoal-store/src/test_support/"
WRITER_RULE = ("only the crate that owns a record kind writes its records, and other crates' "
               "tests record them through shoal-store's seeds; docs/design/daemon.md, under "
               "Live state, says why")


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int
    subject: str
    reason: str
    # The rule the problem breaks, which its error cites.
    rule: str = RULE

    def __str__(self):
        return f"{self.path}:{self.line}: `{self.subject}` {self.reason}"


@dataclass(frozen=True)
class Write:
    """A write of *table* at *path*:*line* by the crate *writer*, or None
    when no crate owns that code."""
    writer: str | None
    table: str
    path: str
    line: int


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


def schema_tables(schema):
    """The tables of the *schema*."""
    db = sqlite3.connect(":memory:")
    db.executescript(schema)
    return {name.lower() for (name,) in db.execute(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite\\_%' "
        "ESCAPE '\\'")}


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
    """Each table of the schemas' *tables*, {table: schema path}, that the
    *listing* names no or several times, each listed table no schema has,
    and each listed owner that is not one of the *crates*; with
    {table: owner}."""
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
                found.append(Problem(LISTING, 0, table, "is listed, but no schema has such a "
                                     "table: remove its entry"))
            owners.setdefault(table, crate)
    found += [Problem(path, 0, table, f"has no owner: list it under its crate in {LISTING}")
              for table, path in sorted(tables.items()) if table not in owners]
    return found, owners


def crate_writes(workspace, texts):
    """Each write of the production *texts* outside the schemas."""
    return [Write(workspace.owner(path), table, path, line)
            for path, text in sorted(texts.items()) if not is_schema(path)
            for table, line in file_writes(path, text)]


def violations(found, owners):
    """The *found* writes of a table that a crate other than their writer
    *owners* own."""
    return [write for write in found if write.writer is not None
            and write.table in owners and owners[write.table] != write.writer]


def excepted(write, exceptions):
    """Whether the *exceptions* of the listing accept the *write*."""
    return write.table in map(str.lower, exceptions.get("crates", {}).get(write.writer, []))


def refused(write, owners):
    return Problem(write.path, write.line, write.table,
                   f"is written by {write.writer}, but {owners[write.table]} owns it: change "
                   f"it through an operation of {owners[write.table]}")


def stale_exceptions(exceptions, broken):
    """Each entry of the listing's *exceptions* that none of the *broken*
    writes matches."""
    crates = {(write.writer, write.table) for write in broken}
    return [Problem(LISTING, 0, f"{crate}: {table}", "is listed as an exception, but the "
                    "crate writes no such table of another owner: remove its entry")
            for crate, written in sorted(exceptions.get("crates", {}).items())
            for table in sorted(map(str.lower, written)) if (crate, table) not in crates]


def made_writers(workspace, path, code, writers):
    """Each writer of *writers*, {writer: owner}, that the Rust file at
    *path*, whose *code* has its comments blanked, makes outside its owner
    and the seeds."""
    crate = workspace.owner(path)
    for writer, owner in sorted(writers.items()):
        if crate == owner or path.startswith(SEEDS):
            continue
        for made in re.finditer(rf"\b{writer}::new\s*\(", code):
            yield Problem(path, code.count("\n", 0, made.start()) + 1, writer,
                          f"is made in {crate}, but {owner} owns its kind: change the records "
                          f"through an operation of {owner}, or in a test through "
                          "shoal-store's seeds", WRITER_RULE)


def writer_problems(root, every, workspace, writers):
    """Each writer of *writers*, {writer: owner}, that a crate other than its
    owner makes in the packages whose directories *every* lie under *root*,
    each public writer *writers* does not name, and each it names that no
    kind declares."""
    found, declared = [], set()
    for path in sources(root, every):
        if not path.endswith(".rs"):
            continue
        text = (Path(root) / path).read_text()
        code = RUST_COMMENT.sub(lambda match: blank(match.group(0)), text)
        for public in PUBLIC_WRITER.finditer(code):
            declared.add(public.group(1))
            if public.group(1) not in writers:
                found.append(Problem(path, code.count("\n", 0, public.start()) + 1,
                                     public.group(1), "can be made by any crate: name the "
                                     f"crate that owns its kind under [writers] in {LISTING}",
                                     WRITER_RULE))
        found += made_writers(workspace, path, code, writers)
    found += [Problem(LISTING, 0, writer, "is listed under [writers], but no kind declares it "
                      "with `writer = pub`: remove its entry", WRITER_RULE)
              for writer in sorted(writers) if writer not in declared]
    found += [Problem(LISTING, 0, writer, f"is owned by {owner}, which is no crate of the "
                      "workspace: name the crate that owns its kind", WRITER_RULE)
              for writer, owner in sorted(writers.items()) if owner not in workspace.directories]
    return found


def problems(root, directories, listing):
    """Every refused write, writer made outside its owner, listing mistake
    and stale exception in the packages whose *directories*, a {crate:
    directories} map, lie under *root*, sorted."""
    every = [directory for owned in directories.values() for directory in owned]
    texts = production_texts(root, every)
    tables = {table: path for path, text in sorted(texts.items()) if is_schema(path)
              for table in schema_tables(text)}
    found, owners = listing_problems(listing, tables, set(directories))
    exceptions = listing.get("exceptions", {})
    workspace = Workspace(directories, {})
    broken = violations(crate_writes(workspace, texts), owners)
    found += [refused(write, owners) for write in broken if not excepted(write, exceptions)]
    found += stale_exceptions(exceptions, broken)
    found += writer_problems(root, every, workspace, listing.get("writers", {}))
    return sorted(found)


def main():
    metadata = cargo_metadata()
    directories = Workspace.from_metadata(metadata).directories
    found = problems(metadata["workspace_root"], directories,
                     tomllib.loads(OWNERS.read_text()))
    for problem in found:
        print(f"::error file={problem.path},line={problem.line}::{problem}; {problem.rule}",
              file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
