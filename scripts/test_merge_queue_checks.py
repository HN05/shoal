"""The merge queue waits for the checks .shoal.toml names, and ci.yml's tested
job skips the same checks on main. A name in one that the other or the jobs
lack would leave every candidate pending, without a limit."""
import json
from pathlib import Path
import re
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = (ROOT / ".forgejo/workflows/ci.yml").read_text()
CHECK = re.compile(r"ci / (?P<job>[\w-]+) [(](?P<label>.*)[)] [(]push[)]")


def queue_checks():
    with open(ROOT / ".shoal.toml", "rb") as config:
        return tomllib.load(config)["merge"]["queue"]["checks"]


def tested_checks():
    """The contexts in the tested job's GATING list."""
    block = re.search(r"^ +GATING: >-\n((?: {12}.*\n)+)", WORKFLOW, re.M)[1]
    return json.loads(" ".join(line.strip() for line in block.splitlines()))


def job(name):
    """The text of the job whose key is *name*, up to the next job."""
    return re.search(rf"^  {name}:\n(.*?)(?=^  [\w-]+:\n|\Z)", WORKFLOW, re.M | re.S)[1]


class MergeQueueChecksTests(unittest.TestCase):
    def test_the_queue_waits_for_the_checks_the_tested_job_skips(self):
        self.assertEqual(queue_checks(), tested_checks())

    def test_each_check_is_a_job_named_by_the_gate(self):
        outputs = re.search(r"^    outputs:\n((?: {6}.*\n)+)", job("gate"), re.M)[1]
        keys = {value.strip(): key.strip()
                for key, value in (line.split(":", 1) for line in outputs.splitlines()
                                   if not line.lstrip().startswith("#"))}
        for check in queue_checks():
            with self.subTest(check=check):
                parts = CHECK.fullmatch(check)
                self.assertIsNotNone(parts, check)
                self.assertIn(parts["label"], keys)
                text = job(parts["job"])
                self.assertRegex(text, re.compile(rf"^    name: {re.escape(parts['job'])}$", re.M))
                self.assertIn(f"needs.gate.outputs.{keys[parts['label']]}", text)

    def test_each_checks_matrix_holds_only_its_label(self):
        # Forgejo adds every matrix value to the job's name, even where the
        # name names the matrix, so another value would rename the check.
        for check in queue_checks():
            with self.subTest(check=check):
                matrix = re.search(r"^      matrix:\n((?: {8}.*\n)+)", job(CHECK.fullmatch(check)["job"]), re.M)[1]
                self.assertEqual([line.split(":")[0].strip() for line in matrix.splitlines()], ["checks"])


if __name__ == "__main__":
    unittest.main()
