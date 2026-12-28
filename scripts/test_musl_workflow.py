"""Exercise ci.yml's musl selection, build commands and required status."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import textwrap
import unittest

import isolated_git
from test_attested_checks import ROOT, job, steps


def script(step):
    return textwrap.dedent(step.split("        run: |\n", 1)[1])


SELECT = script(next(step for step in steps(job("gate")) if "id: musl\n" in step))
REPORT, BUILD = map(script, steps(job("musl-tests")))
ALL = ["shoal-daemon-base", "shoal", "quay"]


class MuslWorkflowTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.output = self.root / "output"
        self.env = isolated_git.environment(self.root, GITHUB_OUTPUT=str(self.output),
                                            CI_TARGET_DIR="target")
        (self.root / "scripts").mkdir()
        for script in ("crates_checks.py", "affected_packages.py"):
            shutil.copy(ROOT / "scripts" / script, self.root / "scripts")
        helpers = self.root / ".forgejo/scripts"
        helpers.mkdir(parents=True)
        shutil.copy(ROOT / ".forgejo/scripts/musl-tests.sh", helpers)
        uname = self.root / "uname"
        uname.write_text("#!/bin/sh\necho Linux\n")
        uname.chmod(0o700)
        self.env["PATH"] = f"{self.root}:{self.env['PATH']}"
        (helpers / "ci-toolchain.sh").write_text("CI_MUSL_TARGET=test-target\n")
        (helpers / "lock-target-dir.sh").write_text('cargo-zigbuild() { echo "$6" >> calls; }\n')

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.root, env=self.env, capture_output=True, check=True)

    def run_step(self, script, **env):
        return subprocess.run(["bash", "-c", script], cwd=self.root, env=self.env | env,
                              capture_output=True, text=True)

    def commit(self, message):
        self.git("add", ".")
        self.git("-c", "user.name=Test", "-c", "user.email=test@example.org",
                 "commit", "-qm", message)

    def select(self, *paths, pr=False):
        self.git("init", "-q")
        self.commit("base")
        for path in paths:
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            (self.root / path).touch()
        self.commit("head")
        result = self.run_step(SELECT, BASE="HEAD^", PULL_REQUEST=str(pr).lower())
        self.assertEqual(result.returncode, 0, result.stderr)
        return dict(line.split("=", 1) for line in self.output.read_text().splitlines())

    def builds(self, base, push=False):
        result = self.run_step(BUILD, BASE=base, PUSH=str(push).lower())
        self.assertEqual(result.returncode, 0, result.stderr)
        return (self.root / "calls").read_text().splitlines()

    def test_gate_only_selects_with_a_usable_base_and_no_attestation(self):
        gate = job("gate")
        self.assertIn("runs-on: docker", gate)
        self.assertIn("if: steps.musl_tests.outputs.attested != 'true' && github.event_name != 'workflow_dispatch'", gate)
        self.assertIn("BASE: ${{ github.event.pull_request.base.sha || github.event.before }}", gate)
        self.assertIn("PULL_REQUEST: ${{ github.event_name == 'pull_request' }}", gate)
        self.assertIn("steps.musl_base.outcome == 'success' && steps.musl_base.outputs.base != ''", gate)
        for name in ("musl_base", "musl"):
            body = gate.split(f"id: {name}\n", 1)[1].split("run:", 1)[0]
            self.assertIn("continue-on-error: true", body)
        self.assertIn("musl_tests_base: ${{ steps.musl.outputs.base }}", gate)
        self.assertIn("BASE: ${{ needs.gate.outputs.musl_tests_base }}", job("musl-tests"))

    def test_empty_selection_reports_a_skip_instead_of_an_attestation(self):
        self.assertEqual(self.select("docs/ci.md"), {"empty": "true"})
        for empty, expected in (("true", "skipping the tests"), ("", "shoal/attest/musl-tests")):
            result = self.run_step(REPORT.replace("${{ github.sha }}", "sha"), EMPTY=empty)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn(expected, result.stdout)

    def test_pr_dependencies_do_not_require_linux(self):
        self.assertEqual(self.select("Cargo.toml", pr=True), {"empty": "true"})

    def test_push_dependencies_run_every_test(self):
        self.assertEqual(self.builds(self.select("Cargo.toml")["base"], push=True), ALL)

    def test_linux_selects_against_the_same_base(self):
        plan = self.select("crates/shoal-daemon-base/src/ownership.rs", "crates/quay/src/main.rs", pr=True)
        self.assertEqual(plan, {"base": "HEAD^"})
        self.assertEqual(self.builds(plan["base"]), ["shoal-daemon-base", "quay"])

    def test_a_failed_selector_cannot_publish_an_empty_selection(self):
        (self.root / "scripts/crates_checks.py").write_text("raise SystemExit(1)\n")
        self.assertNotEqual(self.run_step(SELECT, BASE="HEAD", PULL_REQUEST="false").returncode, 0)
        self.assertFalse(self.output.exists())

    def test_missing_output_runs_every_test(self):
        self.assertEqual(self.builds(""), ALL)
