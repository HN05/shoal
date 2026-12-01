from pathlib import Path
import tempfile
import unittest

import check_transitions as check
from check_stored_json import CORE_SCHEMA

SCHEMA = """CREATE TABLE jobs (id TEXT PRIMARY KEY, state TEXT NOT NULL, seen INTEGER);
CREATE TABLE notes (id TEXT PRIMARY KEY, status TEXT NOT NULL);
"""
DECLARATION = """shoal_store::lifecycle! {
    /// Where a job stands.
    pub JobLifecycle(JobState) in jobs.state by id: JobId {
        Queued => Running;
    }
}
"""
LISTING = {"observations": ["notes.status"]}


class CheckTransitionsTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.write(CORE_SCHEMA, SCHEMA)
        self.write("crates/jobs/src/lifecycle.rs", DECLARATION)

    def write(self, path, text):
        path = self.root / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def found(self, listing=LISTING):
        directories = ("crates/shoal-store/", "crates/jobs/")
        return [(problem.path, problem.line, problem.column)
                for problem in check.problems(self.root, directories, listing)]

    def test_a_set_of_a_declared_column_is_refused_with_its_file_and_line(self):
        self.write("crates/jobs/src/store.rs",
                   'fn f() {\n    db.execute(\n        "UPDATE jobs SET seen=?2,\n'
                   '            state=?3 WHERE id=?1",\n    );\n}\n')
        self.assertEqual(self.found(), [("crates/jobs/src/store.rs", 4, "jobs.state")])

    def test_an_upsert_a_replace_and_a_row_value_set_are_refused(self):
        self.write("crates/jobs/tests/rows.sql",
                   "INSERT INTO jobs(id,state) VALUES (?1,?2)\n"
                   "    ON CONFLICT(id) DO UPDATE SET state=excluded.state;\n"
                   "REPLACE INTO jobs(id,state) VALUES (?1,?2);\n"
                   "UPDATE \"jobs\" AS j SET (seen, state) = (1, ?1);\n")
        self.assertEqual(self.found(), [("crates/jobs/tests/rows.sql", 2, "jobs.state"),
                                        ("crates/jobs/tests/rows.sql", 3, "jobs.state"),
                                        ("crates/jobs/tests/rows.sql", 4, "jobs.state")])

    def test_a_set_after_a_subquery_is_refused(self):
        self.write("crates/jobs/src/store.rs",
                   'const A: &str = "UPDATE jobs SET seen=(SELECT max(seen) FROM jobs '
                   'WHERE id=?1), state=?2";\n'
                   'const B: &str = "INSERT INTO jobs(id) SELECT id FROM s WHERE true '
                   'ON CONFLICT(id) DO UPDATE SET seen=(SELECT 1 FROM s), state=?1";\n')
        self.assertEqual(self.found(), [("crates/jobs/src/store.rs", 1, "jobs.state"),
                                        ("crates/jobs/src/store.rs", 2, "jobs.state")])

    def test_a_set_in_any_conflict_handler_of_an_upsert_is_refused(self):
        self.write("crates/jobs/tests/rows.sql",
                   "INSERT INTO jobs(id,seen,state) VALUES (?1,?2,?3)\n"
                   "    ON CONFLICT(id) DO UPDATE SET seen=excluded.seen\n"
                   "    ON CONFLICT(seen) DO UPDATE SET state=excluded.state;\n")
        self.assertEqual(self.found(), [("crates/jobs/tests/rows.sql", 3, "jobs.state")])

    def test_a_write_is_refused_whatever_the_case_of_its_names(self):
        self.write("crates/jobs/tests/rows.sql",
                   "UPDATE JOBS SET State=?1;\n"
                   "INSERT INTO Jobs(id) VALUES (?1) ON CONFLICT(id) DO UPDATE SET STATE=?2;\n"
                   "REPLACE INTO jobs(ID,STATE) VALUES (?1,?2);\n")
        self.assertEqual(self.found(), [("crates/jobs/tests/rows.sql", 1, "jobs.state"),
                                        ("crates/jobs/tests/rows.sql", 2, "jobs.state"),
                                        ("crates/jobs/tests/rows.sql", 3, "jobs.state")])

    def test_inserts_reads_and_sets_of_other_columns_are_accepted(self):
        self.write("crates/jobs/src/store.rs",
                   'const A: &str = "INSERT INTO jobs(id,state) VALUES (?1,?2)";\n'
                   'const B: &str = "UPDATE jobs SET seen=CASE WHEN state=?2 THEN 1 END '
                   'WHERE state=?2";\n'
                   'const C: &str = "INSERT OR REPLACE INTO jobs(id,seen) VALUES (?1,?2)";\n'
                   'const D: &str = "UPDATE {table} SET {column}=?1 WHERE {key}=?2";\n'
                   '// db.execute("UPDATE jobs SET state=?1")\n')
        self.assertEqual(self.found(), [])

    def test_the_writes_of_an_observation_are_skipped(self):
        self.write("crates/jobs/src/store.rs", 'const A: &str = "UPDATE notes SET status=?1";\n')
        self.assertEqual(self.found(), [])

    def test_a_state_column_declared_neither_way_is_refused(self):
        self.assertEqual(self.found({}), [(CORE_SCHEMA, 0, "notes.status")])

    def test_a_column_of_another_schema_is_read_from_its_own_file(self):
        drafts = "crates/jobs/src/migrations/schema.sql"
        self.write(drafts, "CREATE TABLE drafts (id TEXT PRIMARY KEY, phase TEXT NOT NULL);\n")
        self.assertEqual(self.found(), [(drafts, 0, "drafts.phase")])

    def test_a_declaration_in_a_comment_declares_nothing(self):
        self.write("crates/jobs/src/lifecycle.rs", "// " + DECLARATION.replace("\n", "\n// "))
        self.write("crates/jobs/src/store.rs", 'const A: &str = "UPDATE jobs SET state=?1";\n')
        self.assertEqual(self.found(), [(CORE_SCHEMA, 0, "jobs.state")])

    def test_an_entry_for_a_missing_or_declared_column_is_refused(self):
        listing = {"observations": ["notes.status", "gone.state", "jobs.state"]}
        listed = f"scripts/{check.COLUMNS.name}"
        self.assertEqual(self.found(listing), [(listed, 0, "gone.state"),
                                               (listed, 0, "jobs.state")])


if __name__ == "__main__":
    unittest.main()
