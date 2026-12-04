from dataclasses import replace
from pathlib import Path
import unittest

import migration_numbers as numbers
from renumber_migrations import rustfmt

ROOT = Path(__file__).resolve().parent.parent
FORMAT = rustfmt("2024")


def entries_text(entries):
    return "".join(f'({number}, include_str!("migrations/{number:04d}_{name}.sql"), {step}),'
                   for number, name, step in entries)


def listing(entries, rebuilds=(), version=None, before="mod a;\n"):
    """Core's `migrations.rs` with `entries`, each a (number, name, step)
    tuple, as rustfmt lays it out."""
    version = version if version is not None else entries[-1][0]
    return FORMAT(
        f'{before}\npub static CORE: Schema = Schema {{ name: "core", '
        "version: SCHEMA_VERSION, migrations: MIGRATIONS, rebuilds: REBUILDS };\n\n"
        f"pub const SCHEMA_VERSION: i64 = {version};\n\n"
        f"pub(super) const MIGRATIONS: &[Migration] = &[{entries_text(entries)}];\n\n"
        f"const REBUILDS: &[i64] = &[{', '.join(map(str, rebuilds))}];\n")


def schema_listing(name, entries, rebuilds=(), version=None, before="use a;\n"):
    """The `migrations.rs` of the `name` schema beside core, as rustfmt
    lays it out."""
    version = version if version is not None else (entries[-1][0] if entries else 1)
    return FORMAT(
        f'{before}\npub static SCHEMA: Schema = Schema {{ name: "{name}", '
        f"version: {version}, migrations: MIGRATIONS, "
        f"rebuilds: &[{', '.join(map(str, rebuilds))}] }};\n\n"
        f"const MIGRATIONS: &[Migration] = &[{entries_text(entries)}];\n")


class ParseTests(unittest.TestCase):
    def test_every_schema_s_list_writes_back_unchanged(self):
        for path in sorted(ROOT.glob("crates/*/src/migrations.rs")):
            with self.subTest(path=path.relative_to(ROOT)):
                text = path.read_text()
                listed = numbers.parse(text)
                self.assertEqual(listed.render(FORMAT), text)
                self.assertEqual(listed.latest, listed.version)

    def test_an_empty_list_reads_as_its_version(self):
        listed = numbers.parse(schema_listing("hub", [], version=1))
        self.assertEqual((listed.name, listed.entries, listed.latest), ("hub", [], 1))

    def test_a_list_with_more_than_entries_is_unreadable(self):
        text = listing([(1, "a", "None"), (2, "b", "None")])
        text = text.replace("    (2,", "    // Note.\n    (2,")
        with self.assertRaises(numbers.Unreadable):
            numbers.parse(text)


class RenumberTests(unittest.TestCase):
    def test_renumbering_moves_entries_files_rebuilds_and_the_version(self):
        listed = numbers.parse(listing([(1, "a", "None"), (2, "b", "None")], rebuilds=[1, 2]))
        renumbered = numbers.renumbered(listed, {2: 5})
        self.assertEqual([(entry.number, entry.sql) for entry in renumbered.entries],
                         [(1, "migrations/0001_a.sql"), (5, "migrations/0005_b.sql")])
        self.assertEqual(renumbered.rebuilds, [1, 5])
        self.assertEqual(renumbered.version, 5)
        rendered = renumbered.render(FORMAT)
        self.assertEqual(numbers.parse(rendered).render(FORMAT), rendered)
        self.assertIn("SCHEMA_VERSION: i64 = 5;", rendered)

    def test_a_schema_s_first_migration_renders_into_its_empty_list(self):
        listed = numbers.parse(schema_listing("hub", [], version=1))
        entry = numbers.parse(schema_listing("hub", [(2, "b", "None")])).entries[0]
        rendered = replace(listed, entries=[entry], version=2).render(FORMAT)
        self.assertEqual(rendered, schema_listing("hub", [(2, "b", "None")]))

    def test_citations_of_renumbered_migrations_follow_them(self):
        text = ("//! Migrations 377 and 378: a column.\n"
                "migrate_until(&mut db, 377)?;\nmigrated_to(378)?;\n"
                "-- At migration 378, which adds it:\n"
                'include_str!("migrations/0378_b.sql")\n'
                "-- At migration 300, 377 rows: 377\n")
        renumbered = numbers.renumbered_citations(text, {"core": {377: 380, 378: 381}}, "core")
        self.assertEqual(renumbered,
                         "//! Migrations 380 and 381: a column.\n"
                         "migrate_until(&mut db, 380)?;\nmigrated_to(381)?;\n"
                         "-- At migration 381, which adds it:\n"
                         'include_str!("migrations/0381_b.sql")\n'
                         "-- At migration 300, 380 rows: 377\n")

    def test_a_citation_that_names_its_schema_takes_that_schema_s_number(self):
        schemas = {"core": {2: 4}, "hub": {2: 3}, "daemon-base": {}}
        text = ("-- At hub migration 2\n-- At core migration 2\n-- At migration 2\n"
                "-- At daemon-base migration 2\nmigrate_to(&mut db, &SCHEMA, 2)?;\n")
        self.assertEqual(numbers.renumbered_citations(text, schemas, "hub"),
                         "-- At hub migration 3\n-- At core migration 4\n-- At migration 3\n"
                         "-- At daemon-base migration 2\nmigrate_to(&mut db, &SCHEMA, 3)?;\n")


class MergeTests(unittest.TestCase):
    @staticmethod
    def same_rest(base, ours, theirs):
        """A text merge for sides whose text outside the list only one side
        changes."""
        return theirs if ours == base else ours

    def merge(self, base, ours, theirs):
        return numbers.parse(numbers.merged(base, ours, theirs, merge_text=self.same_rest,
                                            format=FORMAT))

    def test_both_sides_migrations_join_in_version_order(self):
        base = listing([(1, "a", "None")], rebuilds=[1])
        ours = listing([(1, "a", "None"), (2, "main", "None")], rebuilds=[1, 2])
        theirs = listing([(1, "a", "None"), (3, "branch", "None")], rebuilds=[1, 3],
                         before="mod a;\nmod branch;\n")
        merged = self.merge(base, ours, theirs)
        self.assertEqual([entry.number for entry in merged.entries], [1, 2, 3])
        self.assertEqual(merged.rebuilds, [1, 2, 3])
        self.assertEqual(merged.version, 3)
        self.assertIn("mod branch;", merged.text)

    def test_two_first_migrations_of_an_empty_list_join(self):
        base = schema_listing("hub", [])
        ours = schema_listing("hub", [(2, "main", "None")])
        theirs = schema_listing("hub", [(3, "branch", "None")], rebuilds=[3])
        merged = numbers.merged(base, ours, theirs, merge_text=self.same_rest, format=FORMAT)
        self.assertEqual(merged, schema_listing("hub", [(2, "main", "None"),
                                                        (3, "branch", "None")], rebuilds=[3]))

    def test_a_removal_on_one_side_holds(self):
        base = listing([(1, "a", "None"), (2, "b", "None")], rebuilds=[1])
        ours = listing([(2, "b", "None")], rebuilds=[])
        theirs = listing([(1, "a", "None"), (2, "b", "None"), (3, "c", "None")], rebuilds=[1])
        merged = self.merge(base, ours, theirs)
        self.assertEqual([entry.number for entry in merged.entries], [2, 3])
        self.assertEqual(merged.rebuilds, [])

    def test_two_different_migrations_of_one_version_conflict(self):
        base = listing([(1, "a", "None")])
        ours = listing([(1, "a", "None"), (2, "main", "None")])
        theirs = listing([(1, "a", "None"), (2, "branch", "None")])
        with self.assertRaisesRegex(numbers.Conflict, "migration 2"):
            self.merge(base, ours, theirs)

    def test_a_conflict_outside_the_list_is_left_to_the_user(self):
        base = listing([(1, "a", "None")])
        with self.assertRaises(numbers.Conflict):
            numbers.merged(base, base, base, merge_text=lambda *sides: None, format=FORMAT)


if __name__ == "__main__":
    unittest.main()
