from pathlib import Path
import subprocess
import tempfile
import unittest

import isolated_git


SCRIPT = Path(__file__).resolve().parents[1] / ".forgejo/scripts/fetch-base.sh"


class FetchBaseTests(unittest.TestCase):
    """Runs the script in a shallow checkout of an upstream whose `main` has
    three commits and whose `topic` branches off after the first."""

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.environment = isolated_git.environment(self.root)
        self.upstream = self.root / "upstream"
        self.upstream.mkdir()
        self.git(self.upstream, "init", "-q", "--initial-branch=main")
        self.git(self.upstream, "config", "user.name", "Test")
        self.git(self.upstream, "config", "user.email", "test@example.test")
        self.main = [self.commit("first"), self.commit("second"), self.commit("third")]
        self.git(self.upstream, "checkout", "-q", "-b", "topic", self.main[0])
        self.topic = self.commit("topic")
        self.git(self.upstream, "checkout", "-q", "-b", "shoal/queue/main", self.main[2])
        self.candidate = self.commit("candidate")
        self.git(self.upstream, "checkout", "-q", "-b", "stale-candidate", self.main[1])
        self.stale_candidate = self.commit("stale candidate")

    def git(self, directory, *arguments):
        return subprocess.run(["git", "-C", str(directory), *arguments], check=True,
                              env=self.environment, capture_output=True, text=True).stdout.strip()

    def commit(self, message):
        self.git(self.upstream, "commit", "-q", "--allow-empty", "--no-gpg-sign", "-m", message)
        return self.git(self.upstream, "rev-parse", "HEAD")

    def fetch_base(self, event, sha, base, ref="refs/heads/main"):
        """The base the script writes to its output for a job of *event* on
        *ref* that checks out *sha*, or None when it writes none."""
        job = self.root / f"job-{event}-{sha[:8]}-{base[:8]}"
        job.mkdir()
        self.git(job, "init", "-q")
        self.git(job, "remote", "add", "origin", self.upstream.as_uri())
        self.git(job, "fetch", "-q", "--depth", "1", "origin", sha)
        self.git(job, "checkout", "-q", "FETCH_HEAD")
        output = job / "output"
        output.touch()
        result = subprocess.run(
            ["sh", str(SCRIPT)], cwd=job, capture_output=True, text=True,
            env={**self.environment, "GITHUB_EVENT_NAME": event, "GITHUB_OUTPUT": str(output),
                 "BASE": base, "SHA": sha, "TOKEN": "token", "REF": ref})
        self.assertEqual(result.returncode, 0, result.stderr)
        lines = output.read_text().splitlines()
        return lines[0].removeprefix("base=") if lines else None

    def test_a_push_that_builds_on_the_previous_head_compares_with_it(self):
        self.assertEqual(self.fetch_base("push", self.main[2], self.main[1]), self.main[1])

    def test_a_push_that_rewinds_main_compares_with_nothing(self):
        self.assertIsNone(self.fetch_base("push", self.main[1], self.main[2]))

    def test_a_push_that_rewrites_main_compares_with_nothing(self):
        self.assertIsNone(self.fetch_base("push", self.topic, self.main[2]))

    def test_a_pr_compares_with_a_base_that_moved_ahead_of_its_branch(self):
        self.assertEqual(self.fetch_base("pull_request", self.topic, self.main[2]), self.main[2])

    def test_a_new_branch_or_a_dispatch_compares_with_nothing(self):
        self.assertIsNone(self.fetch_base("push", self.main[2], "0" * 40))
        self.assertIsNone(self.fetch_base("workflow_dispatch", self.main[2], ""))

    def test_a_queue_candidate_compares_with_the_head_of_the_branch_it_builds_on(self):
        queue = "refs/heads/shoal/queue/main"
        self.assertEqual(self.fetch_base("push", self.candidate, self.topic, queue), self.main[2])
        self.assertEqual(self.fetch_base("push", self.candidate, "0" * 40, queue), self.main[2])

    def test_a_queue_candidate_that_main_moved_past_compares_with_nothing(self):
        self.assertIsNone(self.fetch_base("push", self.stale_candidate, self.main[0],
                                          "refs/heads/shoal/queue/main"))

    def test_a_queue_of_a_branch_the_upstream_lacks_compares_with_nothing(self):
        self.assertIsNone(self.fetch_base("push", self.candidate, self.main[2],
                                          "refs/heads/shoal/queue/trunk"))

    def test_a_base_the_upstream_lacks_compares_with_nothing(self):
        self.assertIsNone(self.fetch_base("pull_request", self.main[2], "1" * 40))


if __name__ == "__main__":
    unittest.main()
