import unittest
from pathlib import Path

import replay_queue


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
