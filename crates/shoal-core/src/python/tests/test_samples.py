"""The package reads every pinned command's samples, and each of its files
parses as Python 3.9."""
import ast
import json
import sys
import unittest
from pathlib import Path

PYTHON = Path(__file__).resolve().parents[1]
PINS = PYTHON.parents[2] / "shoal-cli" / "tests" / "pins"
sys.path.insert(0, str(PYTHON))

from shoal import _outputs, _runtime  # noqa: E402


def samples(name):
    return json.loads((PINS / f"{name}.samples.json").read_text())


class Samples(unittest.TestCase):
    def assert_reads(self, kind, name):
        for index, sample in enumerate(samples(name)):
            try:
                _runtime.parse(kind, sample)
            except _runtime._Mismatch as mismatch:
                self.fail(f"sample {index} of {name}: {mismatch}")

    def test_each_command_reads_its_samples(self):
        for path, kind in _outputs.OUTPUTS.items():
            with self.subTest(path):
                self.assert_reads(kind, "output/" + path.replace(" ", "/"))

    def test_the_shared_outcomes_read_their_samples(self):
        for kind, name in [(_outputs.ERROR, "error"), (_outputs.APPROVAL, "approval"),
                           (_outputs.HELD, "held")]:
            with self.subTest(name):
                self.assert_reads(kind, name)


class Syntax(unittest.TestCase):
    def test_every_file_parses_as_python_3_9(self):
        files = sorted((PYTHON / "shoal").rglob("*.py"))
        self.assertTrue(files)
        for file in files:
            with self.subTest(str(file)):
                ast.parse(file.read_text(), str(file), feature_version=(3, 9))


if __name__ == "__main__":
    unittest.main()
