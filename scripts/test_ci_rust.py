"""The rust job's steps, which ci.yml runs one by one and `shoal run rust`
runs in full, so a local run attests what the job would check."""
import contextlib
import io
import re
import unittest
from pathlib import Path
from types import SimpleNamespace

import ci_rust
from affected_packages import ALL

WORKFLOW = (Path(__file__).resolve().parents[1] / ".forgejo/workflows/ci.yml").read_text()


def change(packages=ALL, tests=ALL, doctested=True):
    return SimpleNamespace(packages=packages, tests=tests, doctested=doctested)


def planned(step, **kwargs):
    with contextlib.redirect_stdout(io.StringIO()):
        return ci_rust.STEPS[step](change(**kwargs))


def job(name):
    """The text of the job whose key is *name*, up to the next job."""
    return re.search(rf"^  {name}:\n(.*?)(?=^  [\w-]+:\n|\Z)", WORKFLOW, re.M | re.S)[1]


class StepTests(unittest.TestCase):
    def test_every_package_runs_every_test(self):
        run = planned("nextest")
        self.assertEqual(run.argv, ["cargo", "nextest", "run", "--locked", "--profile", "ci"])
        self.assertIn("SHOAL_TEST_REX_ARCHIVE", run.env)

    def test_some_packages_run_their_tests_alone(self):
        run = planned("nextest", packages=["ids"], tests="package(=ids)")
        self.assertEqual(run.argv[-3:], ["--no-tests=pass", "-E", "package(=ids)"])

    def test_packages_without_tests_run_none(self):
        self.assertIsInstance(planned("nextest", packages=["ids"], tests=""), str)

    def test_no_affected_package_skips_the_build_steps(self):
        for step in ("clippy", "nextest", "package-sources", "doctests"):
            with self.subTest(step=step):
                self.assertIsInstance(planned(step, packages=[], tests=""), str)

    def test_format_and_toolchain_run_whatever_the_change(self):
        for step in ("toolchain", "fmt"):
            with self.subTest(step=step):
                self.assertIsInstance(planned(step, packages=[], tests=""), ci_rust.Run)

    def test_clippy_denies_warnings(self):
        self.assertEqual(planned("clippy", packages=["ids"]).env, {"CARGO_BUILD_WARNINGS": "deny"})

    def test_doc_tests_run_only_where_an_affected_package_holds_one(self):
        self.assertIsInstance(planned("doctests", packages=["ids"], doctested=False), str)
        self.assertEqual(planned("doctests", packages=["ids"]).argv, ["cargo", "test", "--locked", "--", "(line "])

    def test_an_empty_base_affects_every_package_without_reading_git(self):
        whole = ci_rust.Change("")
        self.assertEqual((whole.paths, whole.packages, whole.tests), (None, ALL, ALL))


class WorkflowTests(unittest.TestCase):
    def test_the_job_runs_each_step_in_order(self):
        ran = re.findall(r"python3 scripts/ci_rust\.py ([\w-]+) ", job("rust"))
        self.assertEqual(ran, list(ci_rust.STEPS))


if __name__ == "__main__":
    unittest.main()
