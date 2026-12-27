import unittest
from pathlib import Path

import run_curves


class CurvesCommandTests(unittest.TestCase):
    def key(self, *argv):
        options = run_curves.parse(["state.db", "--repository", "shoal", *argv])
        command = run_curves.curves_command(Path("copy.db"), options)
        arguments = command[command.index("--") + 1:]
        self.assertEqual(arguments[:4], ["--store", "copy.db", "--repository", "shoal"])
        return arguments[4:]

    def test_passes_each_kind_of_key_to_the_example(self):
        self.assertEqual(self.key("--command", "test"), ["--command", "test"])
        job = ["--ci-job", "ci.yml", "rust", "shoal,linux"]
        self.assertEqual(self.key(*job), job)
        self.assertEqual(self.key("--seed-build", "target"), ["--seed-build", "target"])

    def test_passes_a_command_s_arguments_whole_and_last(self):
        self.assertEqual(
            self.key("--argv", "cargo", "nextest", "run", "-E", "test(a)"),
            ["--argv", "cargo", "nextest", "run", "-E", "test(a)"],
        )


if __name__ == "__main__":
    unittest.main()
