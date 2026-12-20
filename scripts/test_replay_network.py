import unittest
from pathlib import Path

import replay_network


class ReplayCommandTests(unittest.TestCase):
    def test_names_each_machine_with_its_memory_cores_and_copy(self):
        options = replay_network.parse([
            "--machine", "laptop", "24", "8", "state.db",
            "--machine", "server", "96", "32", "server.db",
            "--intermittent", "laptop", "--agent-cores", "0.5", "--hours", "6", "--json"])

        command = replay_network.replay_command([Path("a.db"), Path("b.db")], options)

        arguments = command[command.index("--") + 1:]
        self.assertEqual(arguments, [
            "--machine", "laptop:24:8:a.db", "--machine", "server:96:32:b.db",
            "--intermittent", "laptop", "--agent-cores", "0.5",
            "--estimates", "calibrated", "--hours", "6", "--json"])

    def test_copies_stay_in_the_copy_directory_whatever_the_machine_names(self):
        options = replay_network.parse([
            "--machine", "../../state", "24", "8", "a.db", "--machine", "/tmp/b", "48", "8", "b.db"])

        copies = replay_network.copy_paths(options, Path("run"))

        self.assertEqual([copy.parent for copy in copies], [Path("run")] * 2)
        self.assertEqual(len(set(copies)), 2)

    def test_refuses_two_machines_of_one_name(self):
        with self.assertRaises(SystemExit):
            replay_network.parse([
                "--machine", "laptop", "24", "8", "a.db", "--machine", "laptop", "48", "8", "b.db"])


if __name__ == "__main__":
    unittest.main()
