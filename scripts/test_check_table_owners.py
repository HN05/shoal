from pathlib import Path
import tempfile
import unittest

import check_table_owners as check

DIRECTORIES = {"shoal-store": ("crates/shoal-store/",), "jobs": ("crates/jobs/",),
               "notes": ("crates/notes/",), "shoal": ("src/", "tests/")}
OWNERS = {"log": "shoal-store", "jobs": "jobs"}
STORE_SCHEMA = "crates/shoal-store/src/migrations/schema.sql"


class CheckTableOwnersTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.write(STORE_SCHEMA, '-- jobs\nCREATE TABLE log (\n    sequence INTEGER\n);\n\n'
                   'CREATE TABLE "jobs" (id TEXT REFERENCES log(sequence));\n')
        self.write("crates/jobs/src/migrations/schema.sql", "-- Nothing.\n")

    def write(self, path, text):
        path = self.root / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def found(self, owners=OWNERS):
        return [(problem.path, problem.line, problem.table)
                for problem in check.problems(self.root, DIRECTORIES, owners)]

    def test_sql_over_a_table_outside_its_owner_and_its_schema_s_crate_is_refused(self):
        query = 'fn f() {\n    db.execute(\n        "DELETE FROM \\\n jobs WHERE id=1",\n    );\n}\n'
        for path in ("crates/jobs/src/store.rs", "crates/shoal-store/src/seeds.rs",
                     "crates/notes/src/store.rs", "crates/notes/tests/store.rs",
                     "tests/integration/jobs.rs"):
            self.write(path, query)
        self.write("crates/notes/src/comments.rs",
                   '// DELETE FROM jobs\nconst KIND: &str = "jobs";\nfn f(from: u8) {}\n'
                   'const LOWER: &str = "delete from jobs";\n')
        self.write("crates/notes/src/migrations/0002_move.sql",
                   "-- SELECT * FROM log;\nCREATE TRIGGER t BEFORE INSERT ON log\n"
                   "BEGIN DELETE FROM main.jobs; END;\n")
        self.write("crates/notes/tests/fixtures/records/jobs.kind.sql",
                   "INSERT INTO jobs(id) VALUES ('a');\n")
        self.assertEqual(self.found(), [("crates/notes/src/migrations/0002_move.sql", 2, "log"),
                                        ("crates/notes/src/migrations/0002_move.sql", 3, "jobs"),
                                        ("crates/notes/src/store.rs", 3, "jobs"),
                                        ("crates/notes/tests/store.rs", 3, "jobs"),
                                        ("tests/integration/jobs.rs", 3, "jobs")])

    def test_an_unlisted_table_and_a_stale_or_unowned_entry_are_refused(self):
        owners = {"gone": "jobs", "jobs": "unknown", "log": "shoal-store"}
        self.assertEqual(self.found(owners), [(check.LISTING, 0, "gone"),
                                              (check.LISTING, 0, "jobs")])
        self.assertEqual(self.found({"log": "shoal-store"}), [(STORE_SCHEMA, 0, "jobs")])


if __name__ == "__main__":
    unittest.main()
