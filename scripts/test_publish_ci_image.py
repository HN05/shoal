import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import textwrap
import unittest

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".forgejo/workflows"
PUBLISH = (WORKFLOWS / "publish-ci-image.yml").read_text()
CALLER = (WORKFLOWS / "ci-image.yml").read_text()
BUILD, PUSH = [textwrap.dedent(step.split("\n      - name:")[0])
               for step in PUBLISH.split("        run: |\n")[1:]]


def workflow_bash():
    check = "((BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] >= 404))"
    for directory in os.get_exec_path():
        bash = shutil.which("bash", path=directory)
        if bash and subprocess.run([bash, "-c", check]).returncode == 0:
            return bash
    return None


BASH = workflow_bash()

DOCKER = f"#!{BASH}\n" + """set -eu
[[ ! -v CI_IMAGE_TOKEN ]]
echo "$DOCKER_CONFIG" >> "$TMPDIR/configs"
echo "$@" >> "$TMPDIR/calls"
case "$1" in
    build)
        tar tf - > "$TMPDIR/files"
        echo sha256:abc > "$DOCKER_CONFIG/id"
        ;;
    tag) test ! -f "$DOCKER_CONFIG/config.json" ;;
    push)
        grep -q 'SE4wNTp0ZXN0' "$DOCKER_CONFIG/config.json"
        exit "${RESULT:-0}"
        ;;
    *) exit 1 ;;
esac
"""


@unittest.skipUnless(BASH, "bash 4.4 or newer is not installed")
class PublishImage(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        docker = self.root / "docker"
        docker.write_text(DOCKER)
        docker.chmod(0o700)
        self.env = dict(PATH=f"{self.root}:/usr/bin:/bin", TMPDIR=temp.name,
                        HOME=temp.name, GIT_CONFIG_NOSYSTEM="1", OWNER="HN05",
                        GITHUB_REF="refs/heads/main",
                        GITHUB_OUTPUT=str(self.root / "output"), NAME="ci-shoal",
                        FILE=".forgejo/ci-image/Containerfile", TAG="", BUILD_ARGS="",
                        CONTEXT_PATHS=textwrap.dedent(CALLER.split("paths: |-\n")[1]
                                                     .split("    secrets:")[0]).strip())

        self.repo = self.root / "repo"
        shutil.copytree(ROOT / ".forgejo/ci-image", self.repo / ".forgejo/ci-image")
        targets = ".forgejo/scripts/release-targets.txt"
        (self.repo / targets).parent.mkdir()
        shutil.copy(ROOT / targets, self.repo / targets)
        (self.repo / "Cargo.toml").touch()
        self.git("init", "-q")
        self.commit_inputs()

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.repo, env=self.env, check=True)

    def commit_inputs(self):
        self.git("add", ".")
        self.git("-c", "user.name=Test", "-c", "user.email=test@example.org",
                 "commit", "-qm", "Update inputs")
        self.git("update-ref", "refs/remotes/origin/main", "HEAD")

    def step(self, script, **env):
        return subprocess.run([BASH, "-c", script], cwd=self.repo, env=self.env | env,
                              capture_output=True, text=True)

    def test_shoal_context_and_tag(self):
        result = self.step(BUILD)
        self.assertEqual(result.returncode, 0, result.stderr)
        files = (self.root / "files").read_text().splitlines()
        for line in (ROOT / self.env["FILE"]).read_text().splitlines():
            if line.startswith("COPY "):
                self.assertIn(line.split()[-2], files)
        self.assertNotIn("Cargo.toml", files)
        rust = (ROOT / self.env["FILE"]).read_text().split("ARG RUST=")[1].splitlines()[0]
        self.assertIn(f"image=git.henriknordvik.com/hn05/ci-shoal:{rust}",
                      (self.root / "output").read_text())

    def test_explicit_tag_and_build_argument(self):
        result = self.step(BUILD, NAME="ci-quay", TAG="node26.12.1-rust1.99",
                           BUILD_ARGS="PNPM=12.14.0", CONTEXT_PATHS=".")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("--build-arg PNPM=12.14.0", (self.root / "calls").read_text())
        self.assertIn("/hn05/ci-quay:node26.12.1-rust1.99", (self.root / "output").read_text())

    def test_only_exact_main_ref_can_build(self):
        for ref in ("refs/heads/Main", "refs/heads/topic", "refs/tags/main", "refs/pull/1/head"):
            result = self.step(BUILD, GITHUB_REF=ref)
            self.assertNotEqual(result.returncode, 0, ref)
        self.assertFalse((self.root / "calls").exists())

    def test_invalid_inputs_stop_before_docker(self):
        for env in [dict(NAME="../other"), dict(TAG="bad\ntag"), dict(BUILD_ARGS="--push")]:
            self.assertNotEqual(self.step(BUILD, **env).returncode, 0, env)
        self.assertFalse((self.root / "calls").exists())

    def test_push_cleans_auth_even_on_failure(self):
        env = dict(IMAGE_ID="sha256:abc", IMAGE="git.henriknordvik.com/hn05/ci-shoal:1.100")
        self.assertNotEqual(self.step(PUSH, **env).returncode, 0)
        self.assertFalse((self.root / "calls").exists())
        for status in (0, 7):
            result = self.step(PUSH, **env, CI_IMAGE_TOKEN="test", RESULT=str(status))
            self.assertEqual(result.returncode, status, result.stderr)
        for config in (self.root / "configs").read_text().splitlines():
            self.assertFalse(Path(config).exists(), config)

    def test_newer_image_inputs_block_push_but_unrelated_changes_do_not(self):
        env = dict(IMAGE_ID="sha256:abc", IMAGE="git.henriknordvik.com/hn05/ci-shoal:test",
                   CI_IMAGE_TOKEN="test")
        (self.repo / "Cargo.toml").write_text("changed")
        self.commit_inputs()
        self.git("checkout", "-q", "--detach", "HEAD~")
        result = self.step(PUSH, **env)
        self.assertEqual(result.returncode, 0, result.stderr)
        (self.repo / self.env["FILE"]).write_text("changed")
        self.commit_inputs()
        self.git("checkout", "-q", "--detach", "HEAD~")
        result = self.step(PUSH, **env)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("newer changes", result.stderr)
