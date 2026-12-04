"""Read, renumber and merge a schema's migration list in its `migrations.rs`,
and renumber what other files cite of it.

Every function here works on text alone. `renumber_migrations.py` reads and
writes the files through Git, and lays them out with rustfmt.
"""

from __future__ import annotations

import re
from dataclasses import dataclass, replace
from typing import Callable, List, Mapping, Optional, Tuple

# Core states its version as a constant, which its `Schema` names; another
# schema states it in its `Schema`.
VERSION = re.compile(r"^(?:pub const SCHEMA_VERSION: i64 = |    version: )(\d+)[;,]$", re.M)
MIGRATIONS = re.compile(
    r"^(?:pub\(super\) )?const MIGRATIONS: &\[Migration\] =(\s*&\[(.*?)\]);$", re.M | re.S)
# A constant the `Schema` names, or the `Schema`'s own field.
REBUILDS = re.compile(r"^(?:const REBUILDS: &\[i64\] =|    rebuilds:)(\s*&\[([\d,\s]*)\])[;,]$",
                      re.M)
NAME = re.compile(r'^    name: "([\w-]+)",$', re.M)
INCLUDE = re.compile(r'include_str!\("([^"]+)"\)')
FILE = re.compile(r"\b(\d{4})_(\w+\.sql)\b")
# A number a sentence names as a migration, after the name of its schema
# where it gives one: "Migration 377", "migrations 371 and 372",
# "-- At hub migration 23".
PROSE = re.compile(
    r"\b(?:([a-z][\w-]*)(\s+))?([Mm]igrations?\s+)(\d+(?:(?:,\s*|,?\s+and\s+)\d+)*)\b")
# A test that migrates to a version: `migrate_until(&mut db, 377)`,
# `migrate_to(&mut db, &SCHEMA, 23)`, `migrated_to(377)`.
CALL = re.compile(r"\b(migrat\w*\((?:\s*&mut\s+\w+\s*,)?(?:\s*&[\w:]+\s*,)?\s*)(\d+)(\s*\))")
NUMBER = re.compile(r"\d+")

# What stands for each numbered region of the list, the same on every side
# while the rest of the file merges as text.
MASKS = ("RENUMBER_MIGRATIONS_VERSION", "RENUMBER_MIGRATIONS_ENTRIES",
         "RENUMBER_MIGRATIONS_REBUILDS")

# Lays out a Rust file's text as rustfmt does.
Format = Callable[[str], str]
# Merges three texts, returning None on a conflict.
MergeText = Callable[[str, str, str], Optional[str]]


class Unreadable(Exception):
    """The file does not hold the migration list in the shape this reads."""


class Conflict(Exception):
    """Both sides changed the same part of the migration list."""


@dataclass(frozen=True)
class Entry:
    """A migration of the list: its version, the SQL file it includes, and
    its tuple on one line, which rustfmt lays out anew."""

    number: int
    sql: str
    text: str

    def renumbered(self, number: int) -> "Entry":
        text = re.sub(r"^\(\d+", f"({number}", self.text, count=1)
        sql = renamed_file(self.sql, {self.number: number})
        return Entry(number, sql, text.replace(f'"{self.sql}"', f'"{sql}"'))


@dataclass(frozen=True)
class MigrationList:
    """The parts of a schema's `migrations.rs` that number migrations, and
    the file's text with a mask in place of each."""

    name: str
    text: str
    version: int
    entries: List[Entry]
    rebuilds: List[int]

    @property
    def latest(self) -> int:
        return self.entries[-1].number if self.entries else self.version

    def render(self, format: Format) -> str:
        """The file's text with this list's version, entries and rebuilds,
        laid out by `format`."""
        entries = "".join(f"    {entry.text},\n" for entry in self.entries)
        values = (str(self.version), f" &[\n{entries}]",
                  f" &[{', '.join(map(str, self.rebuilds))}]")
        text = self.text
        for mask, value in zip(MASKS, values):
            text = text.replace(mask, value)
        return format(text)


def parse(text: str) -> MigrationList:
    """Read the migration list of a schema's `migrations.rs`, refusing a
    file whose list holds more than its entries, which a rewrite would
    drop."""
    name, version, migrations, rebuilds = (
        only(pattern, text) for pattern in (NAME, VERSION, MIGRATIONS, REBUILDS))
    spans = tuple_spans(migrations.group(2))
    if re.sub(r"[\s,]", "", spliced(migrations.group(2), [(span, "") for span in spans])):
        raise Unreadable("the migration list holds more than its entries")
    entries = [entry_of(migrations.group(2)[start:end]) for start, end in spans]
    masked = spliced(text, [(version.span(1), MASKS[0]), (migrations.span(1), MASKS[1]),
                            (rebuilds.span(1), MASKS[2])])
    return MigrationList(name.group(1), masked, int(version.group(1)), entries,
                         [int(number) for number in NUMBER.findall(rebuilds.group(2))])


def only(pattern: re.Pattern, text: str) -> re.Match:
    """The one match of `pattern` in `text`."""
    matches = list(pattern.finditer(text))
    if len(matches) != 1:
        raise Unreadable(f"{len(matches)} matches of {pattern.pattern}, not one")
    return matches[0]


def spliced(text: str, replacements: List[Tuple[Tuple[int, int], str]]) -> str:
    """`text` with each span of `replacements`, which do not overlap, in
    place of its text."""
    for (start, end), value in sorted(replacements, reverse=True):
        text = text[:start] + value + text[end:]
    return text


def tuple_spans(body: str) -> List[Tuple[int, int]]:
    """Where each top-level parenthesized tuple of `body` lies."""
    found, depth, start = [], 0, 0
    for index, character in enumerate(body):
        if character == "(":
            if depth == 0:
                start = index
            depth += 1
        elif character == ")":
            depth -= 1
            if depth == 0:
                found.append((start, index + 1))
    return found


def entry_of(text: str) -> Entry:
    text = on_one_line(text)
    number = re.match(r"\((\d+)", text)
    sql = INCLUDE.search(text)
    if not (number and sql):
        raise Unreadable(f"an entry without a version or SQL file: {text}")
    return Entry(int(number.group(1)), sql.group(1), text)


def on_one_line(text: str) -> str:
    """`text`, Rust that holds no string with whitespace, on one line
    without trailing commas, so that one entry reads the same however
    rustfmt laid it out."""
    text = re.sub(r"\s+", " ", text)
    text = re.sub(r"([(\[]) ", r"\1", text)
    return re.sub(r",? ?([)\]])", r"\1", text)


def renumbered(listed: MigrationList, numbers: Mapping[int, int]) -> MigrationList:
    """`listed` with each version that `numbers` maps taking its new number."""
    return replace(
        listed,
        version=numbers.get(listed.version, listed.version),
        entries=[entry.renumbered(numbers[entry.number]) if entry.number in numbers else entry
                 for entry in listed.entries],
        rebuilds=[numbers.get(number, number) for number in listed.rebuilds],
    )


def renamed_file(path: str, numbers: Mapping[int, int]) -> str:
    """`path` with the version prefix of a migration file that `numbers`
    maps renamed."""
    def rename(match: re.Match) -> str:
        number = int(match.group(1))
        return f"{numbers.get(number, number):04d}_{match.group(2)}"
    return FILE.sub(rename, path)


def renumbered_citations(text: str, schemas: Mapping[str, Mapping[int, int]],
                         default: str) -> str:
    """`text` with each migration it cites by number or file name taking its
    new number. `schemas` maps the name of every schema to its renumbering,
    empty for one that keeps its numbers. A citation that names no schema
    cites `default`'s."""
    own = schemas[default]

    def mapped(digits: str, numbers: Mapping[int, int]) -> str:
        return str(numbers.get(int(digits), int(digits)))

    def prose(match: re.Match) -> str:
        name, space, word, cited = match.groups()
        numbers = schemas[name] if name in schemas else own
        cited = NUMBER.sub(lambda n: mapped(n.group(0), numbers), cited)
        return (f"{name}{space}" if name else "") + word + cited

    text = renamed_file(text, own)
    text = PROSE.sub(prose, text)
    return CALL.sub(lambda m: m.group(1) + mapped(m.group(2), own) + m.group(3), text)


def merged(base: str, ours: str, theirs: str, merge_text: MergeText,
           format: Format) -> str:
    """Merge three versions of a schema's `migrations.rs` whose migrations
    have distinct numbers: the entries and rebuilds as sets, the version as
    the newest, and the rest of the file as text through `merge_text`."""
    lists = [parse(text) for text in (base, ours, theirs)]
    rest = merge_text(*(listed.text for listed in lists))
    if rest is None:
        raise Conflict("the file conflicts outside its migration list")
    if any(rest.count(mask) != 1 for mask in MASKS):
        raise Conflict("a side moved or removed part of the migration list")
    entries = merged_entries(*(listed.entries for listed in lists))
    rebuilds = merged_set(*(set(listed.rebuilds) for listed in lists))
    version = merged_version(*(listed.version for listed in lists))
    return MigrationList(lists[1].name, rest, version, entries, sorted(rebuilds)).render(format)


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
