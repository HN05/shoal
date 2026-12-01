"""Fail when SQL reads, writes or builds a path inside stored JSON, as
AGENTS.md, under Daemon code, says.

It reads each package's `.sql` files under `src/` and `tests/`, and the string
literals of its Rust files there. It leaves out each schema's migrations,
their tests and fixtures, which read the shapes older releases stored, but
reads the schema they generate. `json_each` and `json_tree` may read a bound parameter,
a `journal_append` call takes a `json_object` source, whose keys are its
table's column names, and a `CHECK (json_valid(column))` on a single bare
column marks that the column holds JSON. In a Rust literal it reads `->` only
when the literal holds a keyword of SQL or an operand of SQL follows the
arrow, since text such as `{name} -> {port}` uses arrows too."""
import re
import sys
from dataclasses import dataclass
from pathlib import Path

from affected_packages import Workspace, cargo_metadata

# A path, relative to the workspace root, that holds a schema's migrations,
# their tests or their fixtures.
MIGRATIONS = re.compile(r"crates/[^/]+/(?:src/migrations(?:\.rs|/)|tests/fixtures/)")
# A schema generated from its migrations, which is read as any other source.
SCHEMA = re.compile(r"crates/[^/]+/src/migrations/schema\.sql")
# The core schema, which the store declares.
CORE_SCHEMA = "crates/shoal-store/src/migrations/schema.sql"
SOURCE_DIRECTORIES = ("src/", "tests/")

PATHS = "reads or writes a path inside stored JSON: read a column, or decode the value in Rust"
BUILDS = "builds JSON in SQL: select the columns and build the value in Rust"
ARRAY = ("reads the elements of stored JSON: keep them in a table of their own, "
         "or bind the array as a parameter")
# SQLite reads function names whatever their case.
FUNCTIONS = (
    (re.compile(r"\b(jsonb?_(?:extract|set|insert|replace|remove|patch|type|valid|array_length))"
                r"\s*\(", re.IGNORECASE), PATHS),
    (re.compile(r"\b(jsonb?_(?:object|array|group_array|group_object))\s*\(", re.IGNORECASE),
     BUILDS),
    # A bound parameter: `?`, `?1`, or a name after `:`, `@` or `$`.
    (re.compile(r"\b(jsonb?_(?:each|tree))\s*\((?!\s*(?:\?\d*|[:@$]\w+)\s*\))", re.IGNORECASE),
     ARRAY),
)
# Whatever their right operand, such as a path, a label or a column.
OPERATOR = re.compile(r"(->>?)")
# A word only SQL puts in a Rust literal.
SQL_KEYWORD = re.compile(r"\b(?:select|insert|update|delete|from|where|values|join)\b",
                         re.IGNORECASE)
# What follows an arrow that only SQL writes: a string, a number or a bound
# parameter.
SQL_OPERAND = re.compile(r"\s*(?:'|-?\d|\?|[:@$]\w)")
JOURNAL_SOURCE = re.compile(r"\bjournal_append\s*\(", re.IGNORECASE)
# The mark of a column that holds JSON, with the function as group 1.
JSON_MARK = re.compile(r"\bcheck\s*\(\s*(json_valid)\s*\(\s*\w+\s*\)\s*\)", re.IGNORECASE)
JSON_OBJECT = re.compile(r"json_object(?=\s*\()", re.IGNORECASE)
# A string, a quoted identifier or a comment, each to the end of the text
# when it is left open; group `name` is an identifier's word.
SQL_QUOTED = re.compile(
    r"'(?:[^']|'')*(?:'|$)"
    r"|\"(?:(?P<name>\w+)\"|(?:[^\"]|\"\")*(?:\"|$))"
    r"|`(?:(?P<backticked>\w+)`|[^`]*(?:`|$))"
    r"|\[(?:(?P<bracketed>\w+)\]|[^\]]*(?:\]|$))"
    r"|--[^\n]*|/\*.*?(?:\*/|$)",
    re.DOTALL)
# A Rust line comment, the start of a block comment, or a literal with its
# body as group `raw` or `text`.
RUST_TOKEN = re.compile(
    r"//[^\n]*|(?P<block>/\*)"
    r"|(?<!\w)[bc]?r(?P<hashes>#*)\"(?P<raw>.*?)\"(?P=hashes)"
    r"|(?<!\w)[bc]?\"(?P<text>(?:\\.|[^\"\\])*)\""
    r"|'(?:\\.|[^'\\\n])'",
    re.DOTALL)
# A line continuation takes the whitespace that starts the next line with it.
RUST_ESCAPE = re.compile(r"\\(\n\s*|x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)", re.DOTALL)
# What the escapes that stand for no character of their own stand for.
RUST_ESCAPED = {"n": "\n", "r": "\r", "t": "\t", "0": "\0"}


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int
    function: str
    reason: str

    def __str__(self):
        return f"{self.path}:{self.line}: `{self.function}` {self.reason}"


def blank(match):
    """*match*'s text with everything but its line breaks as spaces, so that
    offsets and line numbers stay."""
    return re.sub(r"[^\n]", " ", match.group(0))


def executable(sql):
    """*sql* with its strings and comments blanked, and each quoted
    identifier that is a word left as that word, since SQLite calls
    `"json_extract"(...)` as it calls `json_extract(...)`."""
    def unquoted(match):
        name = match.group("name") or match.group("backticked") or match.group("bracketed")
        return f" {name} " if name else blank(match)
    return SQL_QUOTED.sub(unquoted, sql)


def call_end(sql, start):
    """The offset just past the parenthesis that closes the one before
    *start* in the [`executable`] *sql*, or its end when none does."""
    depth = 1
    for match in re.finditer(r"[()]", sql[start:]):
        depth += 1 if match.group(0) == "(" else -1
        if depth == 0:
            return start + match.end()
    return len(sql)


def without_journal_sources(sql):
    """The [`executable`] *sql* with the `json_object` that starts each
    `journal_append` call's source blanked; whatever the source holds is
    still read."""
    for call in JOURNAL_SOURCE.finditer(sql):
        source = JSON_OBJECT.search(sql, call.end(), call_end(sql, call.end()))
        if source:
            sql = sql[:source.start()] + " " * len(source.group(0)) + sql[source.end():]
    return sql


def without_json_marks(sql):
    """The [`executable`] *sql* with the function of each `CHECK` that marks a
    column as JSON blanked."""
    def blanked(mark):
        return mark.group(0).replace(mark.group(1), " " * len(mark.group(1)))
    return JSON_MARK.sub(blanked, sql)


def sql_problems(sql, path, line_of, statement=True):
    """Each refused use in *sql*, at the line `line_of` gives its offset.
    Unless *sql* is a `statement`, it reads an arrow only as [`operators`]
    says."""
    code = without_json_marks(without_journal_sources(executable(sql)))
    found = [(match, reason) for pattern, reason in FUNCTIONS for match in pattern.finditer(code)]
    found += [(match, PATHS) for match in operators(code, sql, statement)]
    return [Problem(path, line_of(match.start(1)), match.group(1), reason)
            for match, reason in found]


def operators(code, sql, statement):
    """The arrows of the [`executable`] *code*, which keeps the offsets of
    *sql*. Outside a `statement`, an arrow is SQL's when *code* holds a
    keyword of SQL, when it is `->>`, or when an operand of SQL follows it."""
    keyword = statement or SQL_KEYWORD.search(code)
    return [match for match in OPERATOR.finditer(code)
            if keyword or match.group(1) == "->>" or SQL_OPERAND.match(sql, match.end())]


def rust_literals(source):
    """(text, offsets) of each string literal in Rust *source*, outside
    comments: its text with each escape decoded, and the offset in *source*
    of each character of that text."""
    at = 0
    while token := RUST_TOKEN.search(source, at):
        at = token.end()
        if token.group("block"):
            at = block_comment_end(source, at)
        elif token.group("raw") is not None:
            start = token.start("raw")
            yield token.group("raw"), range(start, token.end("raw"))
        elif token.group("text") is not None:
            yield decoded(token.group("text"), token.start("text"))


def block_comment_end(source, at):
    """The offset past the end of the Rust block comment whose `/*` ends
    at *at*; Rust nests block comments."""
    depth = 1
    for mark in re.finditer(r"/\*|\*/", source[at:]):
        depth += 1 if mark.group(0) == "/*" else -1
        if depth == 0:
            return at + mark.end()
    return len(source)


def decoded(body, start):
    """(text, offsets) of the body of a Rust string literal at *start*."""
    text, offsets, at = [], [], 0
    for escape in RUST_ESCAPE.finditer(body):
        text.append(body[at:escape.start()])
        offsets.extend(range(start + at, start + escape.start()))
        character = escaped(escape.group(1))
        text.append(character)
        offsets.extend([start + escape.start()] * len(character))
        at = escape.end()
    text.append(body[at:])
    offsets.extend(range(start + at, start + len(body)))
    return "".join(text), offsets


def escaped(code):
    """The text the Rust escape `\\{code}` stands for: one character, or
    none for a line continuation."""
    if code[0] == "\n":
        return ""
    if code[0] in "xu" and len(code) > 1:
        return chr(int(code.strip("xu{}").replace("_", ""), 16))
    return RUST_ESCAPED.get(code, code)


def file_problems(path, text):
    """Each refused use in the file at *path*, which holds *text*."""
    def line_at(offset):
        return text.count("\n", 0, offset) + 1
    if path.endswith(".sql"):
        return sql_problems(text, path, line_at)
    return [problem for body, offsets in rust_literals(text)
            for problem in sql_problems(body, path, lambda at, offsets=offsets: line_at(offsets[at]),
                                        statement=False)]


def is_schema(path):
    """Whether *path* holds a schema generated from its migrations."""
    return SCHEMA.fullmatch(path) is not None


def skipped(path):
    return not is_schema(path) and MIGRATIONS.match(path) is not None


def sources(root, directories):
    """The workspace-relative path of each Rust and SQL file in `src/` and
    `tests/` of the package *directories* under *root*."""
    root = Path(root)
    for directory in sorted(set(directories)):
        roots = (directory,) if directory in SOURCE_DIRECTORIES else (
            directory + source for source in SOURCE_DIRECTORIES)
        for source_root in roots:
            for path in sorted((root / source_root).rglob("*")):
                relative = path.relative_to(root).as_posix()
                if path.suffix in (".rs", ".sql") and path.is_file() and not skipped(relative):
                    yield relative


def problems(root, directories):
    """Every refused use in the packages whose *directories* lie under
    *root*, sorted."""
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
