from pathlib import Path
import unittest

import migration_numbers as numbers

STORE_LIST = Path(__file__).resolve().parent.parent / "crates/shoal-store/src/migrations.rs"


def listing(entries, rebuilds=(), version=None, before="mod a;\n"):
    """A `migrations.rs` with `entries`, each a (number, name, step) tuple
    rustfmt lays out on one line."""
    body = "".join(f'    ({number}, include_str!("migrations/{number:04d}_{name}.sql"), {step}),\n'
                   for number, name, step in entries)
    version = version if version is not None else entries[-1][0]
    return (f"{before}\npub const SCHEMA_VERSION: i64 = {version};\n\n"
            f"pub(super) const MIGRATIONS: &[Migration] = &[\n{body}];\n\n"
            f"const REBUILDS: &[i64] = &[{', '.join(map(str, rebuilds))}];\n")


class ParseTests(unittest.TestCase):
    def test_the_store_list_writes_back_unchanged(self):
        text = STORE_LIST.read_text()
        listed = numbers.parse(text)
        self.assertEqual(listed.render(), text)
        self.assertEqual(listed.latest, listed.version)

    def test_a_list_with_more_than_entries_is_unreadable(self):
        text = listing([(1, "a", "None")]).replace("    (1,", "    // Note.\n    (1,")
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
        rendered = renumbered.render()
        self.assertEqual(numbers.parse(rendered).render(), rendered)
        self.assertIn("SCHEMA_VERSION: i64 = 5;", rendered)

    def test_an_entry_that_outgrows_one_line_is_laid_out_a_part_per_line(self):
        name = "x" * 21
        entry = numbers.parse(listing([(999, name, "None")])).entries[0]
        self.assertNotIn("\n", entry.text)
        self.assertEqual(entry.renumbered(1000).text,
                         f'(\n        1000,\n        include_str!("migrations/1000_{name}.sql"),'
                         "\n        None,\n    )")

    def test_rebuilds_wrap_once_their_numbers_pass_rustfmt_s_array_width(self):
        short = [341, 344, 352, 353, 372, 383, 384, 386, 387, 401, 403, 406]
        self.assertEqual(numbers.rebuilds_line(short),
                         f"const REBUILDS: &[i64] = &[{', '.join(map(str, short))}];")
        wrapped = numbers.rebuilds_line(short + [409])
        self.assertTrue(wrapped.startswith("const REBUILDS: &[i64] = &[\n    341,"), wrapped)

    def test_citations_of_renumbered_migrations_follow_them(self):
        text = ("//! Migrations 377 and 378: a column.\n"
                "migrate_until(&mut db, 377)?;\nmigrated_to(378)?;\n"
                "-- At migration 378, which adds it:\n"
                'include_str!("migrations/0378_b.sql")\n'
                "-- At migration 300, 377 rows: 377\n")
        self.assertEqual(numbers.renumbered_citations(text, {377: 380, 378: 381}),
                         "//! Migrations 380 and 381: a column.\n"
                         "migrate_until(&mut db, 380)?;\nmigrated_to(381)?;\n"
                         "-- At migration 381, which adds it:\n"
                         'include_str!("migrations/0381_b.sql")\n'
                         "-- At migration 300, 380 rows: 377\n")


class MergeTests(unittest.TestCase):
    @staticmethod
    def same_rest(base, ours, theirs):
        """A text merge for sides whose text outside the list only one side
        changes."""
        return theirs if ours == base else ours

    def merge(self, base, ours, theirs):
        return numbers.parse(numbers.merged(base, ours, theirs, merge_text=self.same_rest))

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
            numbers.merged(base, base, base, merge_text=lambda *sides: None)


if __name__ == "__main__":
    unittest.main()
