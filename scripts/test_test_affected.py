import contextlib
import io
import unittest
from unittest import mock

import test_affected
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


class MainTests(unittest.TestCase):
    def test_an_empty_filterset_runs_nothing(self):
        output = io.StringIO()
        with mock.patch.object(test_affected, "affected_tests", lambda base: ""), \
                mock.patch.object(test_affected.sys, "argv", ["test_affected.py", "main"]), \
                mock.patch.object(test_affected.subprocess, "run") as run, \
                contextlib.redirect_stdout(output):
            self.assertEqual(test_affected.main(), 0)
        run.assert_not_called()
        self.assertEqual(output.getvalue(), "no test is affected by the commits since main\n")


if __name__ == "__main__":
    unittest.main()
