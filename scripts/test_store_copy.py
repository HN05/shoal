import sqlite3
import tempfile
import unittest
from pathlib import Path

import store_copy


class CopyStoreTests(unittest.TestCase):
    def test_copies_the_rows_and_leaves_the_store_as_it_was(self):
        with tempfile.TemporaryDirectory() as directory:
            store, copy = Path(directory) / "state.db", Path(directory) / "out" / "copy.db"
            db = sqlite3.connect(store)
            db.execute("CREATE TABLE log (seq INTEGER)")
            db.execute("INSERT INTO log VALUES (1)")
            db.commit()
            db.close()

            store_copy.copy_store(store, copy)

            rows = sqlite3.connect(copy).execute("SELECT seq FROM log").fetchall()
            self.assertEqual(rows, [(1,)])
            kept = sqlite3.connect(store).execute("SELECT count(*) FROM log").fetchone()
            self.assertEqual(kept, (1,))

    def test_refuses_to_copy_a_store_onto_itself_and_leaves_it(self):
        with tempfile.TemporaryDirectory() as directory:
            store = Path(directory) / "state.db"
            sqlite3.connect(store).close()

            with self.assertRaises(ValueError):
                store_copy.copy_store(store, store)

            self.assertTrue(store.exists())
