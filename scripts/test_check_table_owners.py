from pathlib import Path
import tempfile
import unittest

import check_table_owners as check
from check_stored_json import CORE_SCHEMA

SCHEMA = """CREATE TABLE jobs (id TEXT PRIMARY KEY);
CREATE TABLE notes (id TEXT PRIMARY KEY, job_id TEXT);
"""
DIRECTORIES = {"shoal-store": ("crates/shoal-store/",), "jobs": ("crates/jobs/",),
               "notes": ("crates/notes/",)}
LISTING = {"owners": {"jobs": ["jobs"], "notes": ["notes"]}}


class CheckTableOwnersTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.write(CORE_SCHEMA, SCHEMA)

    def write(self, path, text):
        path = self.root / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def found(self, listing=LISTING):
        return [(problem.path, problem.line, problem.subject)
                for problem in check.problems(self.root, DIRECTORIES, listing)]

    def test_a_write_from_another_crate_is_refused_with_its_file_and_line(self):
        self.write("crates/jobs/src/store.rs",
                   'fn f() {\n    db.execute(\n        "INSERT INTO jobs(id) VALUES (?1)",\n'
                   '    );\n    db.execute(\n        "UPDATE \\"notes\\" SET job_id=?2\n'
                   '            WHERE id=?1",\n    );\n}\n')
        self.write("crates/jobs/src/rows.sql",
                   "DELETE FROM notes;\nREPLACE INTO notes(id) VALUES (1);\n"
                   "INSERT OR IGNORE INTO Notes(id) VALUES (1) ON CONFLICT DO NOTHING;\n")
        self.assertEqual(self.found(), [("crates/jobs/src/rows.sql", 1, "notes"),
                                        ("crates/jobs/src/rows.sql", 2, "notes"),
                                        ("crates/jobs/src/rows.sql", 3, "notes"),
                                        ("crates/jobs/src/store.rs", 6, "notes")])

    def test_a_lifecycle_declared_on_another_owners_table_is_refused(self):
        self.write("crates/jobs/src/lifecycle.rs",
                   "shoal_store::lifecycle! {\n"
                   "    pub NoteLifecycle(NoteState) in notes.state by id: NoteId {\n"
                   "        Open => Closed;\n    }\n}\n")
        self.assertEqual(self.found(), [("crates/jobs/src/lifecycle.rs", 2, "notes")])

    def test_each_schema_s_tables_are_read_from_its_own_file(self):
        notes = "crates/notes/src/migrations/schema.sql"
        self.write(CORE_SCHEMA, "CREATE TABLE jobs (id TEXT PRIMARY KEY);\n")
        self.write(notes, "CREATE TABLE notes (id TEXT PRIMARY KEY, job_id TEXT);\n"
                          "CREATE TABLE drafts (id TEXT PRIMARY KEY);\n")
        self.assertEqual(self.found(), [(notes, 0, "drafts")])

    def test_writes_in_test_code_and_comments_are_skipped(self):
        write = 'const A: &str = "DELETE FROM notes";\n'
        self.write("crates/jobs/src/lib.rs",
                   "#[cfg(test)]\nmod tests;\n#[cfg(any(test, feature = \"test-support\"))]\n"
                   "pub mod fake;\n#[cfg(test)]\nmod inline {\n    " + write + "}\n"
                   "// " + write)
        self.write("crates/jobs/src/tests.rs", write)
        self.write("crates/jobs/src/fake.rs", write)
        self.write("crates/jobs/src/fake/rows.rs", write)
        self.write("crates/jobs/src/stand_in/rows.rs", write)
        self.write("crates/jobs/tests/rows.rs", write)
        self.assertEqual(self.found(), [])

    def test_a_listed_exception_accepts_the_crates_writes(self):
        self.write("crates/jobs/src/store.rs", 'const A: &str = "DELETE FROM notes";\n')
        listing = {**LISTING, "exceptions": {"crates": {"jobs": ["notes"]}}}
        self.assertEqual(self.found(listing), [])

    def test_an_exception_that_matches_no_write_is_refused(self):
        listing = {**LISTING, "exceptions": {"crates": {"jobs": ["notes"]}}}
        self.assertEqual(self.found(listing), [(check.LISTING, 0, "jobs: notes")])

    def test_an_unlisted_missing_or_twice_listed_table_is_refused(self):
        listing = {"owners": {"jobs": ["jobs", "gone"], "notes": ["jobs"],
                                         "unknown": []}}
        self.assertEqual(self.found(listing), [(CORE_SCHEMA, 0, "notes"),
                                               (check.LISTING, 0, "gone"),
                                               (check.LISTING, 0, "jobs"),
                                               (check.LISTING, 0, "unknown")])

    def declare_job_writer(self):
        self.write("crates/shoal-store/src/jobs.rs",
                   "// writer = pub CommentWriter;\nstored_record! {\n"
                   "    pub JobKind(Job) kind jobs { }\n    schema = crate::CORE;\n"
                   "    writer = pub JobWriter;\n    samples = vec![];\n}\n")

    def test_a_public_writer_made_outside_its_owner_and_the_seeds_is_refused(self):
        self.declare_job_writer()
        make = "fn f() {\n    tx.put(&JobWriter::new(), job);\n}\n"
        for path in ("crates/jobs/src/store.rs", "crates/jobs/src/store/tests.rs",
                     "crates/shoal-store/src/test_support/seeds.rs",
                     "crates/notes/src/store.rs", "crates/notes/src/store/tests.rs",
                     "crates/shoal-store/src/jobs/tests.rs"):
            self.write(path, make)
        self.write("crates/notes/src/comments.rs", "// JobWriter::new()\n")
        listing = {**LISTING, "writers": {"JobWriter": "jobs"}}
        self.assertEqual(self.found(listing), [("crates/notes/src/store.rs", 2, "JobWriter"),
                                               ("crates/notes/src/store/tests.rs", 2,
                                                "JobWriter"),
                                               ("crates/shoal-store/src/jobs/tests.rs", 2,
                                                "JobWriter")])

    def test_an_unlisted_public_writer_and_a_stale_or_unowned_entry_are_refused(self):
        self.declare_job_writer()
        listing = {**LISTING, "writers": {"GoneWriter": "jobs", "JobWriter": "unknown"}}
        self.assertEqual(self.found(listing), [(check.LISTING, 0, "GoneWriter"),
                                               (check.LISTING, 0, "JobWriter")])
        self.assertEqual(self.found(), [("crates/shoal-store/src/jobs.rs", 5, "JobWriter")])
        rules = {problem.rule for problem in check.problems(self.root, DIRECTORIES, listing)}
        self.assertEqual(rules, {check.WRITER_RULE})


if __name__ == "__main__":
    unittest.main()
