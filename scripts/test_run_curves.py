import sqlite3
import tempfile
import unittest
from pathlib import Path

import run_curves


class CopyStoreTests(unittest.TestCase):
    def test_copies_the_rows_and_leaves_the_store_as_it_was(self):
        with tempfile.TemporaryDirectory() as directory:
            store, copy = Path(directory) / "state.db", Path(directory) / "out" / "copy.db"
            db = sqlite3.connect(store)
            db.execute("CREATE TABLE log (seq INTEGER)")
            db.execute("INSERT INTO log VALUES (1)")
            db.commit()
            db.close()

            run_curves.copy_store(store, copy)

            rows = sqlite3.connect(copy).execute("SELECT seq FROM log").fetchall()
            self.assertEqual(rows, [(1,)])
            kept = sqlite3.connect(store).execute("SELECT count(*) FROM log").fetchone()
            self.assertEqual(kept, (1,))


    def test_refuses_to_copy_a_store_onto_itself_and_leaves_it(self):
        with tempfile.TemporaryDirectory() as directory:
            store = Path(directory) / "state.db"
            sqlite3.connect(store).close()

            with self.assertRaises(ValueError):
                run_curves.copy_store(store, store)

            self.assertTrue(store.exists())


class CurvesCommandTests(unittest.TestCase):
    def key(self, *argv):
        options = run_curves.parse(["state.db", "--repository", "shoal", *argv])
        command = run_curves.curves_command(Path("copy.db"), options)
        arguments = command[command.index("--") + 1:]
        self.assertEqual(arguments[:4], ["--store", "copy.db", "--repository", "shoal"])
        return arguments[4:]

    def test_passes_each_kind_of_key_to_the_example(self):
        self.assertEqual(self.key("--command", "test"), ["--command", "test"])
        self.assertEqual(self.key("--ci-job", "ci.yml", "rust"), ["--ci-job", "ci.yml", "rust"])
        self.assertEqual(self.key("--seed-build"), ["--seed-build"])

    def test_passes_a_command_s_arguments_whole_and_last(self):
        self.assertEqual(
            self.key("--argv", "cargo", "nextest", "run", "-E", "test(a)"),
            ["--argv", "cargo", "nextest", "run", "-E", "test(a)"],
        )


if __name__ == "__main__":
    unittest.main()
