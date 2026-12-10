import unittest

from test_affected import DEFAULT_BASE, nextest_command, split_arguments


class SplitArgumentsTests(unittest.TestCase):
    def test_a_leading_non_option_names_the_base(self):
        self.assertEqual(split_arguments(["main", "--no-fail-fast"]), ("main", ["--no-fail-fast"]))

    def test_without_one_the_base_is_the_default(self):
        self.assertEqual(split_arguments(["--no-fail-fast", "x"]),
                         (DEFAULT_BASE, ["--no-fail-fast", "x"]))
        self.assertEqual(split_arguments([]), (DEFAULT_BASE, []))


class NextestCommandTests(unittest.TestCase):
    def test_a_filterset_selects_the_tests(self):
        self.assertEqual(nextest_command("package(=cli)", ["--no-fail-fast"]),
                         ["cargo", "nextest", "run", "-E", "package(=cli)", "--no-fail-fast"])

    def test_all_runs_every_test(self):
        self.assertEqual(nextest_command("all", ["x"]), ["cargo", "nextest", "run", "x"])

    def test_an_empty_filterset_runs_nothing(self):
        self.assertIsNone(nextest_command("", []))


if __name__ == "__main__":
    unittest.main()
