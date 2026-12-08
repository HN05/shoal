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
    def test_passes_each_schedule_and_the_memory_to_the_replay(self):
        options = replay_queue.parse(
            ["state.db", "--memory-gib", "48", "--schedule", "balanced", "--schedule", "speed"])

        command = replay_queue.replay_command(Path("copy.db"), options)

        arguments = command[command.index("--") + 1:]
        self.assertEqual(arguments, [
            "--store", "copy.db", "--memory-gib", "48", "--hours", "24",
            "--schedule", "balanced", "--schedule", "speed"])


if __name__ == "__main__":
    unittest.main()
