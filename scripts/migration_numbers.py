"""Read, renumber and merge the store's migration list in `migrations.rs`, and
renumber what other files cite of it.

Every function here works on text alone. `renumber_migrations.py` reads and
writes the files through Git.
"""

from __future__ import annotations

import re
from dataclasses import dataclass, replace
from typing import Callable, Dict, List, Optional

# rustfmt keeps a tuple on one line while its contents fit this width.
TUPLE_WIDTH = 60
# rustfmt's line width.
LINE_WIDTH = 100
# rustfmt's default `array_width`: 60% of its `max_width`.
ARRAY_WIDTH = 60

VERSION = re.compile(r"^pub const SCHEMA_VERSION: i64 = (\d+);$", re.M)
MIGRATIONS = re.compile(r"^pub\(super\) const MIGRATIONS: &\[Migration\] = &\[\n(.*?)^\];$",
                        re.M | re.S)
REBUILDS = re.compile(r"^const REBUILDS: &\[i64\] = &\[(.*?)\];$", re.M | re.S)
INCLUDE = re.compile(r'include_str!\("([^"]+)"\)')
FILE = re.compile(r"\b(\d{4})_(\w+\.sql)\b")
# A number a sentence names as a migration: "Migration 377", "migrations
# 371 and 372", "-- At migration 380".
PROSE = re.compile(r"\b([Mm]igrations?\s+)(\d+(?:(?:,\s*|,?\s+and\s+)\d+)*)\b")
# A test that migrates to a version: `migrate_until(&mut db, 377)`,
# `migrated_to(377)`.
CALL = re.compile(r"\b(migrat\w*\((?:\s*&mut\s+\w+\s*,)?\s*)(\d+)(\s*\))")
NUMBER = re.compile(r"\d+")

# What stands for each region of the list while the rest of the file merges.
MASKS = ("// renumber_migrations: SCHEMA_VERSION",
         "// renumber_migrations: MIGRATIONS",
         "// renumber_migrations: REBUILDS")


class Unreadable(Exception):
    """The file does not hold the migration list in the shape this reads."""


class Conflict(Exception):
    """Both sides changed the same part of the migration list."""


@dataclass(frozen=True)
class Entry:
    """A migration of the list: its version, the SQL file it includes, and
    its tuple as rustfmt lays it out, without indentation or trailing comma."""

    number: int
    sql: str
    text: str

    def renumbered(self, number: int) -> "Entry":
        text = re.sub(r"^\((\s*)\d+", lambda m: f"({m.group(1)}{number}", self.text, count=1)
        sql = renamed_file(self.sql, {self.number: number})
        text = text.replace(f'"{self.sql}"', f'"{sql}"')
        return Entry(number, sql, laid_out(text))


@dataclass(frozen=True)
class MigrationList:
    """The parts of `migrations.rs` that number migrations, and the text
    around them."""

    text: str
    version: int
    entries: List[Entry]
    rebuilds: List[int]

    @property
    def latest(self) -> int:
        return self.entries[-1].number if self.entries else self.version

    def render(self) -> str:
        """The file's text with this list's version, entries and rebuilds."""
        text = VERSION.sub(lambda _: f"pub const SCHEMA_VERSION: i64 = {self.version};",
                           self.text, 1)
        body = "".join(f"    {entry.text},\n" for entry in self.entries)
        text = spliced(text, MIGRATIONS.search(text), body)
        return REBUILDS.sub(lambda _: rebuilds_line(self.rebuilds), text, 1)


def spliced(text: str, match: re.Match, body: str) -> str:
    """`text` with `body` in place of `match`'s first group."""
    return text[:match.start(1)] + body + text[match.end(1):]


def parse(text: str) -> MigrationList:
    """Read the migration list of `migrations.rs`, refusing a file that this
    would not write back unchanged."""
    version = VERSION.search(text)
    migrations = MIGRATIONS.search(text)
    rebuilds = REBUILDS.search(text)
    if not (version and migrations and rebuilds):
        raise Unreadable("no SCHEMA_VERSION, MIGRATIONS or REBUILDS where expected")
    entries = [entry_of(tuple_text) for tuple_text in tuples(migrations.group(1))]
    numbers = [int(number) for number in NUMBER.findall(rebuilds.group(1))]
    parsed = MigrationList(text, int(version.group(1)), entries, numbers)
    if parsed.render() != text:
        raise Unreadable("the migration list holds more than its entries")
    return parsed


def tuples(body: str) -> List[str]:
    """The top-level parenthesized tuples of `body`."""
    found, depth, start = [], 0, 0
    for index, character in enumerate(body):
        if character == "(":
            if depth == 0:
                start = index
            depth += 1
        elif character == ")":
            depth -= 1
            if depth == 0:
                found.append(body[start:index + 1])
    return found


def entry_of(text: str) -> Entry:
    number = re.match(r"\(\s*(\d+)", text)
    sql = INCLUDE.search(text)
    if not (number and sql):
        raise Unreadable(f"an entry without a version or SQL file: {text}")
    return Entry(int(number.group(1)), sql.group(1), text)


def laid_out(text: str) -> str:
    """`text`, a tuple of short parts, as rustfmt lays it out: on one line
    while its contents fit, else one part per line."""
    if "\n" in text:
        return text
    parts = split_top_level(text[1:-1])
    if len(", ".join(parts)) <= TUPLE_WIDTH:
        return text
    return "(\n" + "".join(f"        {part},\n" for part in parts) + "    )"


def split_top_level(text: str) -> List[str]:
    parts, depth, current = [], 0, ""
    for character in text:
        depth += {"(": 1, ")": -1}.get(character, 0)
        if character == "," and depth == 0:
            parts.append(current.strip())
            current = ""
        else:
            current += character
    if current.strip():
        parts.append(current.strip())
    return parts


def rebuilds_line(numbers: List[int]) -> str:
    """`REBUILDS` as rustfmt lays it out."""
    items = [str(number) for number in numbers]
    line = f"const REBUILDS: &[i64] = &[{', '.join(items)}];"
    # rustfmt keeps an array on one line only while its elements fit its
    # `array_width`, as well as the line its width.
    if len(", ".join(items)) <= ARRAY_WIDTH and len(line) <= LINE_WIDTH:
        return line
    lines, current = [], ""
    for item in items:
        candidate = f"{current} {item}," if current else f"    {item},"
        if len(candidate) > LINE_WIDTH:
            lines.append(current)
            candidate = f"    {item},"
        current = candidate
    lines.append(current)
    return "const REBUILDS: &[i64] = &[\n" + "\n".join(lines) + "\n];"


def renumbered(listed: MigrationList, numbers: Dict[int, int]) -> MigrationList:
    """`listed` with each version that `numbers` maps taking its new number."""
    return replace(
        listed,
        version=numbers.get(listed.version, listed.version),
        entries=[entry.renumbered(numbers[entry.number]) if entry.number in numbers else entry
                 for entry in listed.entries],
        rebuilds=[numbers.get(number, number) for number in listed.rebuilds],
    )


def renamed_file(path: str, numbers: Dict[int, int]) -> str:
    """`path` with the version prefix of a migration file that `numbers`
    maps renamed."""
    def rename(match: re.Match) -> str:
        number = int(match.group(1))
        return f"{numbers.get(number, number):04d}_{match.group(2)}"
    return FILE.sub(rename, path)


def renumbered_citations(text: str, numbers: Dict[int, int]) -> str:
    """`text` with each migration it cites by number or file name, and that
    `numbers` maps, taking its new number."""
    def mapped(digits: str) -> str:
        return str(numbers.get(int(digits), int(digits)))

    text = renamed_file(text, numbers)
    text = PROSE.sub(lambda m: m.group(1) + NUMBER.sub(lambda n: mapped(n.group(0)), m.group(2)),
                     text)
    return CALL.sub(lambda m: m.group(1) + mapped(m.group(2)) + m.group(3), text)


def masked(listed: MigrationList) -> str:
    """The file's text with each numbered region replaced by a line that is
    the same on every side, so the rest merges as text."""
    text = VERSION.sub(MASKS[0], listed.text, 1)
    text = MIGRATIONS.sub(MASKS[1], text, 1)
    return REBUILDS.sub(MASKS[2], text, 1)


def merged(base: str, ours: str, theirs: str,
           merge_text: Callable[[str, str, str], Optional[str]]) -> str:
    """Merge three versions of `migrations.rs` whose migrations have distinct
    numbers: the entries and rebuilds as sets, the version as the newest,
    and the rest of the file as text through `merge_text`, which returns
    None on a conflict."""
    lists = [parse(text) for text in (base, ours, theirs)]
    rest = merge_text(*(masked(listed) for listed in lists))
    if rest is None:
        raise Conflict("the file conflicts outside its migration list")
    if any(rest.count(mask) != 1 for mask in MASKS):
        raise Conflict("a side moved or removed part of the migration list")
    entries = merged_entries(*(listed.entries for listed in lists))
    rebuilds = merged_set(*(set(listed.rebuilds) for listed in lists))
    version = merged_version(*(listed.version for listed in lists))
    text = rest.replace(MASKS[0], f"pub const SCHEMA_VERSION: i64 = {version};")
    text = text.replace(MASKS[1], "pub(super) const MIGRATIONS: &[Migration] = &[\n];")
    text = text.replace(MASKS[2], "const REBUILDS: &[i64] = &[];")
    return MigrationList(text, version, entries, sorted(rebuilds)).render()


def merged_entries(base: List[Entry], ours: List[Entry], theirs: List[Entry]) -> List[Entry]:
    """The entries of a three-way merge keyed by version: a side's change or
    removal wins over the other's keeping, and two different changes to one
    version conflict."""
    base_by, ours_by, theirs_by = ({entry.number: entry for entry in side}
                                   for side in (base, ours, theirs))
    result = []
    for number in sorted(set(base_by) | set(ours_by) | set(theirs_by)):
        original, mine, other = base_by.get(number), ours_by.get(number), theirs_by.get(number)
        if mine == other:
            chosen = mine
        elif mine == original:
            chosen = other
        elif other == original:
            chosen = mine
        else:
            raise Conflict(f"both sides changed migration {number}")
        if chosen is not None:
            result.append(chosen)
    return result


def merged_set(base: set, ours: set, theirs: set) -> set:
    return (ours & theirs) | (ours - base) | (theirs - base)


def merged_version(base: int, ours: int, theirs: int) -> int:
    if ours == base:
        return theirs
    if theirs == base:
        return ours
    return max(ours, theirs)
