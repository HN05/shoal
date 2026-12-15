import sqlite3
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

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

    def test_a_live_store_uses_its_daemon(self):
        with tempfile.TemporaryDirectory() as directory, patch("store_copy.Path.is_socket", return_value=True):
            root = Path(directory).resolve()
            copy = root / "copy.db"

            def dump(command, check):
                self.assertTrue(check)
                self.assertEqual(command[:-1], [
                    "shoal", "--state-dir", str(root), "daemon", "dump", "--database"])
                Path(command[-1]).write_bytes(b"snapshot")

            with patch("store_copy.subprocess.run", side_effect=dump):
                store_copy.copy_store(root / "state.db", copy)
            self.assertEqual(copy.read_bytes(), b"snapshot")

    def test_a_locked_offline_copy_fails_without_replacing_the_previous_copy(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            store, copy = root / "offline.db", root / "copy.db"
            copy.write_bytes(b"previous")
            db = sqlite3.connect(store)
            try:
                db.execute("BEGIN EXCLUSIVE")
                with self.assertRaisesRegex(ValueError, "locked"):
                    store_copy.copy_store(store, copy)
            finally:
                db.close()
            self.assertEqual(copy.read_bytes(), b"previous")
