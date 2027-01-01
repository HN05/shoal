import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / ".forgejo" / "scripts" / "publish-report.sh"
API = "https://forge.test/api/v1"

# Logs each request and answers it from the open issues and labels in its directory.
CURL = """\
import json, sys
from pathlib import Path

args = sys.argv[1:]
root = Path(__file__).parent
method = args[args.index("-X") + 1]
url = args[-1]
data = next((a[1:] for a in args if a.startswith("@")), None)
with open(root / "requests.jsonl", "a") as log:
    log.write(json.dumps({"method": method, "url": url,
                          "data": json.loads(Path(data).read_text()) if data else None}) + "\\n")
if method == "GET" and "/issues?" in url:
    page = int(url.rsplit("page=", 1)[1])
    print(json.dumps(json.loads((root / "issues.json").read_text()) if page == 1 else []))
elif method == "GET" and "/labels?" in url:
    print((root / "labels.json").read_text())
else:
    print(json.dumps({"html_url": "https://forge.test/issue"}))
"""

LABELS = [{"id": 1, "name": "area/infra"}, {"id": 2, "name": "type/bug"}, {"id": 3, "name": "ready"}]


def issue(number, title, body=""):
    return {"number": number, "title": title, "body": body}


class PublishReportTests(unittest.TestCase):
    def publish(self, body, issues, **env):
        """Runs the script against a forge whose open issues are *issues*; returns the
        result and the requests that change the forge."""
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            (root / "issues.json").write_text(json.dumps(issues))
            (root / "labels.json").write_text(json.dumps(LABELS))
            (root / "curl.py").write_text(CURL)
            curl = root / "curl"
            curl.write_text(f'#!/bin/sh\nexec "{sys.executable}" "{root}/curl.py" "$@"\n')
            curl.chmod(0o755)
            (root / "body.md").write_text(body)
            env = {**os.environ, "PATH": f"{root}{os.pathsep}{os.environ['PATH']}",
                   "FORGE_API": API, "FORGE_REPO": "o/r", "FORGE_TOKEN": "t", **env}
            result = subprocess.run(["sh", str(SCRIPT), str(root / "body.md")], env=env,
                                    capture_output=True, text=True, check=False)
            log = root / "requests.jsonl"
            requests = [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []
        return result, [r for r in requests if r["method"] != "GET"]

    def test_a_report_replaces_the_body_of_the_oldest_issue_with_its_marker(self):
        body = "<!-- report -->\nnew\n"
        result, changes = self.publish(body, [issue(5, "Other", "text"), issue(9, "Report", "<!-- report -->\nold"),
                                              issue(7, "Report", "<!-- report -->\nolder")])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(changes, [{"method": "PATCH", "url": f"{API}/repos/o/r/issues/7", "data": {"body": body}}])

    def test_a_report_refuses_a_body_without_its_marker(self):
        result, changes = self.publish("new\n", [])
        self.assertEqual(result.returncode, 2)
        self.assertIn("marker comment", result.stderr)
        self.assertEqual(changes, [])

    def test_a_failure_comments_on_the_open_issue_with_its_title(self):
        result, changes = self.publish("failed\n", [issue(4, "crates failed", "<!-- report -->"),
                                                    issue(8, "Nightly crates check failed", "plan")],
                                       ISSUE_MODE="failure", ISSUE_TITLE="Nightly crates check failed")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(changes, [{"method": "POST", "url": f"{API}/repos/o/r/issues/8/comments",
                                    "data": {"body": "failed\n"}}])

    def test_a_failure_without_an_open_issue_opens_one_with_its_labels(self):
        result, changes = self.publish("failed\n", [issue(4, "Something else")], ISSUE_MODE="failure",
                                       ISSUE_TITLE="Nightly crates check failed", ISSUE_LABELS="area/infra,ready")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(changes, [{"method": "POST", "url": f"{API}/repos/o/r/issues", "data": {
            "title": "Nightly crates check failed", "body": "failed\n", "labels": [1, 3]}}])

    def test_new_opens_an_issue_beside_an_open_one_with_its_title(self):
        result, changes = self.publish("failed\n", [issue(8, "Nightly crates check failed")], ISSUE_MODE="new",
                                       ISSUE_TITLE="Nightly crates check failed", ISSUE_LABELS="area/infra,ready")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(changes, [{"method": "POST", "url": f"{API}/repos/o/r/issues", "data": {
            "title": "Nightly crates check failed", "body": "failed\n", "labels": [1, 3]}}])

    def test_an_unknown_mode_is_refused(self):
        result, changes = self.publish("failed\n", [], ISSUE_MODE="evergreen")
        self.assertEqual(result.returncode, 2)
        self.assertIn("evergreen", result.stderr)
        self.assertEqual(changes, [])


if __name__ == "__main__":
    unittest.main()
