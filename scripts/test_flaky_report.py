import os
from pathlib import Path
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / ".forgejo" / "scripts" / "flaky-report.sh"


class FlakyReportTests(unittest.TestCase):
    def report(self, findings):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "findings.md"
            if findings is not None:
                path.write_text(findings)
            return subprocess.run(["sh", str(SCRIPT), str(path)], cwd=root, check=True,
                                  env={"PATH": os.environ["PATH"], "RUN_URL": "https://run",
                                       "PLATFORM": "macOS"},
                                  capture_output=True, text=True).stdout

    def test_holds_the_platform_its_findings_and_the_run(self):
        report = self.report("| `a tests::bad` |\n")
        self.assertIn("failed on macOS", report)
        self.assertNotIn("flaky", report.split("---")[0])
        self.assertIn("\n\n| `a tests::bad` |\n\n---\n[run log](https://run)", report)

    def test_says_that_a_hunt_without_findings_broke(self):
        report = self.report(None)
        self.assertIn("It broke before it could report.", report)
        self.assertNotIn("flaky", report.split("---")[0])


if __name__ == "__main__":
    unittest.main()
