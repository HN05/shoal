"""The dependency report lists each outdated direct dependency of the workspace's members once, naming the members that declare it."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / ".forgejo" / "scripts" / "dependency-report.sh"

AUDIT = {"vulnerabilities": {"list": []}, "warnings": {}}


def dependency(name, project, latest, kind="Normal"):
    return {"name": name, "project": project, "compat": "---", "latest": latest,
            "kind": kind, "platform": None}


def member(name, dependencies=(), inherited=None):
    """cargo-outdated's object for one member; `inherited` lists what it takes from [workspace.dependencies]."""
    report = {"crate_name": name, "dependencies": list(dependencies)}
    if inherited is not None:
        report["workspace_dependencies"] = list(inherited)
    return report


class DependencyReportTests(unittest.TestCase):
    def report(self, outdated):
        """Runs the report against a cargo whose `outdated` prints `outdated` and whose `audit` finds nothing."""
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            (root / "outdated.json").write_text(outdated)
            (root / "audit.json").write_text(json.dumps(AUDIT))
            cargo = root / "cargo"
            cargo.write_text(f'#!/bin/sh\ncat "{root}/$1.json"\n')
            cargo.chmod(0o755)
            # The report runs a tool only once it finds it installed.
            for tool in ("cargo-audit", "cargo-outdated"):
                (root / tool).write_text("#!/bin/sh\n")
                (root / tool).chmod(0o755)
            env = {**os.environ, "PATH": f"{root}{os.pathsep}{os.environ['PATH']}"}
            return subprocess.run(["sh", str(SCRIPT)], env=env,
                                  capture_output=True, text=True, check=False)

    def outdated_rows(self, *members):
        result = self.report("".join(json.dumps(m) + "\n" for m in members))
        self.assertEqual(result.returncode, 0, result.stderr)
        section = result.stdout.split("## Outdated direct dependencies", 1)[1]
        return [line for line in section.splitlines() if line.startswith("| ") and "| crate |" not in line]

    def test_a_dependency_several_members_declare_is_one_row_naming_them(self):
        rows = self.outdated_rows(
            member("core", inherited=[dependency("anyhow", "1.0.1", "1.0.2")]),
            member("cli", inherited=[dependency("anyhow", "1.0.1", "1.0.2", "Development")]),
            member("hub", [dependency("hyper", "1.1.0", "1.2.0")]),
        )
        self.assertEqual(rows, [
            "| anyhow | 1.0.1 | — | 1.0.2 | cli (dev), core |",
            "| hyper | 1.1.0 | — | 1.2.0 | hub |",
        ])

    def test_members_on_different_versions_get_a_row_each(self):
        rows = self.outdated_rows(
            member("core", [dependency("syn", "2.0.1", "3.0.0")]),
            member("derive", [dependency("syn", "3.0.0", "3.0.1")]),
        )
        self.assertEqual(rows, [
            "| syn | 2.0.1 | — | 3.0.0 | core |",
            "| syn | 3.0.0 | — | 3.0.1 | derive |",
        ])

    def test_output_that_is_not_one_object_per_member_makes_the_report_incomplete(self):
        result = self.report(json.dumps({"dependencies": []}))
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("report incomplete, cargo outdated failed", result.stdout, result.stdout)


if __name__ == "__main__":
    unittest.main()
