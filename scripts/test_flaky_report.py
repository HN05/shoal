import os
from pathlib import Path
import subprocess
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parents[1] / ".forgejo" / "scripts"
LINUX = "### Linux\n\nNo test failed in 5 rounds without load and 5 under load."
MACOS = "### macOS\n\n| `a tests::bad` |"


def missing(platform):
    return f"### {platform}\n\n> [!WARNING]\n> No rounds have finished on {platform} in this run."


class FlakyReportTests(unittest.TestCase):
    def report(self, **sections):
        with tempfile.TemporaryDirectory() as root:
            return subprocess.run(["sh", str(SCRIPTS / "flaky-report.sh")], cwd=root, check=True,
                                  env={"PATH": os.environ["PATH"], "RUN_URL": "https://run",
                                       **sections},
                                  capture_output=True, text=True).stdout

    def test_starts_with_the_marker_that_finds_the_issue(self):
        self.assertTrue(self.report().startswith("<!-- shoal:flaky-test-report -->\n"))

    def test_holds_both_platforms_sections_and_the_run(self):
        report = self.report(LINUX=LINUX, MACOS=MACOS)
        self.assertIn(f"{LINUX}\n\n{MACOS}\n\n---\n[run log](https://run)", report)
        self.assertNotIn("[!WARNING]", report)

    def test_names_a_platform_without_rounds(self):
        report = self.report(LINUX=LINUX, MACOS="")
        self.assertIn(f"{LINUX}\n\n{missing('macOS')}", report)
        self.assertIn(f"{missing('Linux')}", self.report(MACOS=MACOS))


class FlakyRoundsStepTests(unittest.TestCase):
    def test_hands_the_section_and_the_status_to_later_steps(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            python = root / "python3"
            # Takes the script, --rounds N and --section FILE.
            python.write_text('#!/bin/sh\necho "log of $3 rounds"\n'
                              'printf "### Linux\\n\\nfound\\n" > "$5"\nexit 1\n')
            python.chmod(0o755)
            step = subprocess.run(
                ["sh", str(SCRIPTS / "flaky-rounds.sh")], cwd=root, check=True,
                env={"PATH": f"{root}{os.pathsep}{os.environ['PATH']}", "ROUNDS": "3",
                     "GITHUB_OUTPUT": str(root / "output"), "GITHUB_ENV": str(root / "env")},
                capture_output=True, text=True)
            self.assertEqual(step.stdout, "log of 3 rounds\n")
            self.assertEqual((root / "output").read_text(),
                             "section<<END_OF_SECTION\n### Linux\n\nfound\nEND_OF_SECTION\n")
            self.assertEqual((root / "env").read_text(), "ROUNDS_STATUS=1\n")


if __name__ == "__main__":
    unittest.main()
