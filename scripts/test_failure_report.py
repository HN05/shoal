import os
from pathlib import Path
import subprocess
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / ".forgejo" / "scripts" / "failure-report.sh"


class FailureReportTests(unittest.TestCase):
    def body(self, log):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "crates.log"
            if log is not None:
                path.write_text(log)
            env = {**os.environ, "RUN_URL": "https://forge.test/runs/7",
                   "SOURCE": "https://forge.test/src/branch/main/.forgejo/workflows/crates.yml",
                   "CHECK": "The nightly crates check",
                   "RERUN": "shoal ci run crates.yml --branch main"}
            result = subprocess.run(["sh", str(SCRIPT), str(path)], env=env, cwd=root,
                                    capture_output=True, text=True, check=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout

    def test_the_excerpt_is_the_failed_checks_output(self):
        body = self.body("steps:\ncheck a\ncheck b\n==> check a\nok a\n==> check-tests b\n"
                         "error[E0277]: the trait bound is not satisfied\n")
        self.assertIn("The nightly crates check failed on `main` at ", body)
        self.assertIn("in `check-tests b`", body)
        excerpt = body.split("~~~text\n", 1)[1].split("~~~", 1)[0]
        self.assertEqual(excerpt, "==> check-tests b\nerror[E0277]: the trait bound is not satisfied\n")
        self.assertIn("run `shoal ci run crates.yml --branch main` to check it", body)
        self.assertIn("[run log](https://forge.test/runs/7) · [`.forgejo/workflows/crates.yml`]"
                      "(https://forge.test/src/branch/main/.forgejo/workflows/crates.yml)", body)

    def test_the_excerpt_keeps_the_end_of_a_long_output(self):
        body = self.body("==> check a\n" + "".join(f"line {n}\n" for n in range(300)))
        excerpt = body.split("~~~text\n", 1)[1].split("~~~", 1)[0].splitlines()
        self.assertEqual((len(excerpt), excerpt[-1]), (150, "line 299"))

    def test_a_failure_before_any_check_quotes_the_whole_log(self):
        body = self.body("no CI toolchain for sparc\n")
        self.assertIn("before a check started", body)
        self.assertIn("~~~text\nno CI toolchain for sparc\n~~~", body)

    def test_a_missing_log_says_so(self):
        self.assertIn("left no log", self.body(None))


if __name__ == "__main__":
    unittest.main()
