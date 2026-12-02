from pathlib import Path
import tempfile
import unittest

import check_triggers as check

TABLES = """CREATE TABLE jobs (id TEXT PRIMARY KEY, state TEXT);
CREATE TABLE notes (id TEXT PRIMARY KEY, job_id TEXT);
"""
RECORDS = """CREATE TRIGGER job_started AFTER UPDATE OF state ON jobs
WHEN NEW.state='running' BEGIN
    SELECT journal_append('started', NEW.id, json_object('state', NEW.state));
    SELECT journal_append('noted', job_id, json_object('id', NEW.id))
        FROM notes WHERE job_id=NEW.id AND id IN (SELECT id FROM notes);
END;
"""
WRITES = """CREATE TRIGGER job_removed AFTER DELETE ON jobs BEGIN
    SELECT journal_append('removed', OLD.id, json_object());
    DELETE FROM notes WHERE job_id=OLD.id;
END;
"""
SELECTS_MORE = """CREATE TRIGGER job_checked AFTER INSERT ON jobs BEGIN
    SELECT journal_append('created', NEW.id, json_object()), length(NEW.id);
END;
"""
OTHER_FUNCTION = """CREATE TRIGGER job_failed AFTER INSERT ON jobs BEGIN
    SELECT RAISE(ABORT, 'journal_append(');
END;
"""


class CheckTriggersTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def write(self, crate, text):
        path = self.root / "crates" / crate / "src/migrations/schema.sql"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(TABLES + text)

    def found(self):
        return [(problem.path, problem.line, problem.trigger)
                for problem in check.problems(self.root)]

    def test_a_trigger_that_only_records_events_passes(self):
        self.write("jobs", RECORDS)
        self.assertEqual(self.found(), [])

    def test_a_trigger_that_writes_a_table_is_refused_with_its_file_and_line(self):
        self.write("jobs", RECORDS + WRITES)
        self.assertEqual(self.found(),
                         [("crates/jobs/src/migrations/schema.sql", 9, "job_removed")])

    def test_a_trigger_that_selects_more_than_a_journal_call_is_refused(self):
        self.write("jobs", SELECTS_MORE)
        self.write("notes", OTHER_FUNCTION)
        self.assertEqual([trigger for _, _, trigger in self.found()],
                         ["job_checked", "job_failed"])


if __name__ == "__main__":
    unittest.main()
