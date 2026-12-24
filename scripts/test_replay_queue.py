import unittest
from pathlib import Path

import replay_queue


class ReplayCommandTests(unittest.TestCase):
    def test_passes_the_memory_and_the_window_to_the_replay(self):
        options = replay_queue.parse([
            "state.db", "--memory-gib", "48", "--cores", "16", "--hours", "6", "--json"])

        command = replay_queue.replay_command(Path("copy.db"), options)

        arguments = command[command.index("--") + 1:]
        self.assertEqual(arguments, [
            "--store", "copy.db", "--memory-gib", "48", "--critical-gib", "48", "--cores", "16",
            "--estimates", "calibrated", "--hours", "6", "--json"])

    def test_passes_the_agents_cores_only_where_given(self):
        options = replay_queue.parse(["state.db", "--memory-gib", "48", "--agent-cores", "0.5"])

        command = replay_queue.replay_command(Path("copy.db"), options)

        self.assertEqual(command[-2:], ["--agent-cores", "0.5"])

    def test_passes_the_critical_level_and_the_estimates_to_the_replay(self):
        options = replay_queue.parse([
            "state.db", "--memory-gib", "48", "--critical-gib", "56", "--estimates", "recorded"])

        command = replay_queue.replay_command(Path("copy.db"), options)

        arguments = command[command.index("--") + 1:]
        self.assertEqual(arguments[4:6], ["--critical-gib", "56"])
        self.assertEqual(arguments[8:10], ["--estimates", "recorded"])

    def test_passes_the_ram_swap_and_load_only_where_given(self):
        options = replay_queue.parse([
            "state.db", "--memory-gib", "48", "--ram-gib", "64", "--swap-gib", "32",
            "--load", "full"])

        command = replay_queue.replay_command(Path("copy.db"), options)

        self.assertEqual(command[-6:], [
            "--ram-gib", "64", "--swap-gib", "32", "--load", "full"])
        unset = replay_queue.replay_command(
            Path("copy.db"), replay_queue.parse(["state.db", "--memory-gib", "48"]))
        self.assertNotIn("--load", unset)

    def test_passes_the_policy_and_how_the_machine_answers_only_where_given(self):
        options = replay_queue.parse([
            "state.db", "--memory-gib", "48", "--policy", "feedback", "--delay-seconds", "10",
            "--paging-mib", "500", "--pause-frees", "0.5", "--tokens", "--follow",
            "--fitting"])

        command = replay_queue.replay_command(Path("copy.db"), options)

        self.assertEqual(command[-11:], [
            "--policy", "feedback", "--delay-seconds", "10", "--paging-mib", "500",
            "--pause-frees", "0.5", "--tokens", "--follow", "--fitting"])


if __name__ == "__main__":
    unittest.main()
