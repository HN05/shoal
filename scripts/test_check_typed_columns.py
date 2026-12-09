from pathlib import Path
import tempfile
import unittest

import check_typed_columns as check
from check_stored_json import CORE_SCHEMA

SCHEMA = """CREATE TABLE jobs (
    id TEXT PRIMARY KEY,
    owner TEXT REFERENCES owners(id),
    state TEXT NOT NULL,
    record TEXT NOT NULL CHECK (json_valid(record)),
    flag INTEGER NOT NULL CHECK (flag IN (0, 1)),
    slot INTEGER UNIQUE,
    queued_at INTEGER,
    finished_at INTEGER,
    label TEXT
);
CREATE INDEX jobs_waiting ON jobs(queued_at) WHERE finished_at IS NULL;
"""
DECLARATION = """shoal_store::lifecycle! {
    pub JobLifecycle(JobState) in jobs.state by id: JobId {
        Queued => Running;
    }
}
"""
HUB_SCHEMA = "crates/shoal-hub/src/migrations/schema.sql"


class CheckTypedColumnsTests(unittest.TestCase):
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

    def found(self, listed=(), observations=(), base=None):
        directories = ("crates/shoal-store/", "crates/shoal-hub/", "crates/jobs/")
        listing = {"columns": {"jobs": list(listed)}}
        return [(problem.path, problem.line, problem.column)
                for problem in check.problems(self.root, directories, listing,
                                              {"observations": list(observations)}, base)]

    def test_a_column_nothing_enforces_is_refused_at_its_table(self):
        self.assertEqual(self.found(), [(CORE_SCHEMA, 1, "jobs.label")])

    def test_a_listed_column_is_accepted(self):
        self.assertEqual(self.found(listed=["label"]), [])

    def test_an_observation_is_accepted(self):
        self.write(CORE_SCHEMA, SCHEMA.replace("label TEXT", "status TEXT"))
        self.assertEqual(self.found(observations=["jobs.status"]), [])

    def test_a_lifecycle_is_accepted_only_where_declared(self):
        self.write("crates/jobs/src/lifecycle.rs", "")
        self.assertEqual(self.found(listed=["label"]), [(CORE_SCHEMA, 1, "jobs.state")])

    def test_a_column_a_schema_declares_a_record_reference_is_accepted(self):
        self.write("crates/jobs/src/migrations.rs",
                   'const TABLE_REFERENCES: &[TableReference] = &[\n'
                   '    table_reference("jobs", "label", Cascade),\n];\n')
        self.assertEqual(self.found(), [])
        self.write("crates/jobs/src/migrations.rs",
                   'TableReference {\n    table: "jobs",\n    column: "label",\n'
                   '    kind: "labels",\n    on_remove: OnRemove::Refuse,\n}\n')
        self.assertEqual(self.found(), [])

    def test_a_column_only_a_table_check_names_is_accepted(self):
        self.write(CORE_SCHEMA, SCHEMA.replace(
            "    label TEXT\n", "    label TEXT,\n    CHECK (label IS NULL OR flag = 1)\n"))
        self.assertEqual(self.found(), [])

    def test_a_column_named_only_as_a_function_or_in_a_string_is_refused(self):
        self.write(CORE_SCHEMA, SCHEMA.replace("label TEXT", "length TEXT").replace(
            "CHECK (flag IN (0, 1))", "CHECK (flag IN (0, 1) AND length('length') > 0)"))
        self.assertEqual(self.found(), [(CORE_SCHEMA, 1, "jobs.length")])

    def test_a_column_of_an_expression_index_is_accepted(self):
        self.write(CORE_SCHEMA, SCHEMA + "CREATE INDEX jobs_label ON jobs(lower(label));\n")
        self.assertEqual(self.found(), [])

    def test_each_schema_is_read_and_its_table_located(self):
        self.write(HUB_SCHEMA, "\nCREATE TABLE \"hub_jobs\" (id TEXT PRIMARY KEY, note TEXT);\n")
        self.assertEqual(self.found(listed=["label"]), [(HUB_SCHEMA, 2, "hub_jobs.note")])

    def test_an_entry_that_names_no_column_or_an_enforced_one_is_refused(self):
        self.assertEqual(self.found(listed=["label", "gone", "slot"]),
                         [("scripts/typed_columns.toml", 0, "jobs.gone"),
                          ("scripts/typed_columns.toml", 0, "jobs.slot")])

    def test_an_entry_the_base_lacks_is_refused(self):
        self.write(CORE_SCHEMA, SCHEMA.replace("label TEXT", "label TEXT, note TEXT"))
        base = {"columns": {"jobs": ["label"]}}
        self.assertEqual(self.found(listed=["label", "note"], base=base),
                         [("scripts/typed_columns.toml", 0, "jobs.note")])


if __name__ == "__main__":
    unittest.main()
