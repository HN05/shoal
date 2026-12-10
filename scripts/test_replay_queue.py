import sqlite3
import tempfile
import unittest
from pathlib import Path

import replay_queue


class CopyStoreTests(unittest.TestCase):
    def test_copies_the_rows_and_leaves_the_store_as_it_was(self):
        with tempfile.TemporaryDirectory() as directory:
            store, copy = Path(directory) / "state.db", Path(directory) / "out" / "copy.db"
            db = sqlite3.connect(store)
            db.execute("CREATE TABLE queue_waits (started_at INTEGER, record TEXT)")
            db.execute("INSERT INTO queue_waits VALUES (1, '{}')")
            db.commit()
            db.close()

            replay_queue.copy_store(store, copy)

            rows = sqlite3.connect(copy).execute("SELECT started_at FROM queue_waits").fetchall()
            self.assertEqual(rows, [(1,)])
            kept = sqlite3.connect(store).execute("SELECT count(*) FROM queue_waits").fetchone()
            self.assertEqual(kept, (1,))


class ReplayCommandTests(unittest.TestCase):
    def test_passes_the_memory_and_the_window_to_the_replay(self):
        options = replay_queue.parse(["state.db", "--memory-gib", "48", "--hours", "6", "--json"])

        command = replay_queue.replay_command(Path("copy.db"), options)

        arguments = command[command.index("--") + 1:]
        self.assertEqual(arguments, [
            "--store", "copy.db", "--memory-gib", "48", "--critical-gib", "48",
            "--estimates", "calibrated", "--hours", "6", "--json"])

    def test_passes_the_critical_level_and_the_estimates_to_the_replay(self):
        options = replay_queue.parse([
            "state.db", "--memory-gib", "48", "--critical-gib", "56", "--estimates", "recorded"])

        command = replay_queue.replay_command(Path("copy.db"), options)

        arguments = command[command.index("--") + 1:]
        self.assertEqual(arguments[4:8], ["--critical-gib", "56", "--estimates", "recorded"])


if __name__ == "__main__":
    unittest.main()
