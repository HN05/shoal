import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import isolated_git
import profile_shoal


class SummarizeTests(unittest.TestCase):
    def test_sums_timing_lines_per_machine_and_subject_costliest_first(self):
        lines = [("caller", "profile request 4.0ms list_workspaces"),
                 ("caller", "profile run 10.0ms git status"),
                 ("caller", "profile request 2.0ms list_workspaces"),
                 ("owner", "profile request 1.0ms list_workspaces"),
                 ("caller", "Daemon listening"),
                 ("caller", "profile run 30.0ms git status")]
        self.assertEqual(profile_shoal.summarize(lines, 2), [
            ("caller", "run", "git status", 2, 20.0, 30.0),
            ("caller", "request", "list_workspaces", 2, 3.0, 4.0),
            ("owner", "request", "list_workspaces", 1, 0.5, 1.0),
        ])


class SettledTests(unittest.TestCase):
    CLI = ["profile call 40.0ms space_log"]

    def test_waits_for_the_caller_s_request_of_each_call(self):
        owner_only = [("owner", "profile request 3.0ms space_log")]
        self.assertFalse(profile_shoal.settled(owner_only, "caller", self.CLI))
        caller = [("caller", "profile request 38.0ms space_log")]
        self.assertTrue(profile_shoal.settled(caller, "caller", self.CLI))

    def test_waits_for_an_answer_to_each_forwarded_link_call(self):
        lines = [("caller", "profile request 38.0ms space_log"),
                 ("caller", "profile link 35.0ms forward space_log"),
                 ("caller", "profile link 2.0ms report"),
                 ("hub", "profile answer 30.0ms forward space_log"),
                 ("hub", "profile link 25.0ms serve space_log")]
        self.assertFalse(profile_shoal.settled(lines, "caller", self.CLI))
        answered = lines + [("owner", "profile answer 20.0ms serve space_log")]
        self.assertTrue(profile_shoal.settled(answered, "caller", self.CLI))


class IsolationTests(unittest.TestCase):
    def test_fixture_leaves_the_invoking_repository_and_settings_alone(self):
        with tempfile.TemporaryDirectory() as root:
            caller, sandbox = Path(root, "caller"), Path(root, "sandbox")
            sandbox.mkdir()
            plain = isolated_git.environment(root)
            subprocess.run(["git", "init", "-q", str(caller)], env=plain, check=True)
            inherited = {"GIT_DIR": str(caller / ".git"), "GIT_WORK_TREE": str(caller),
                         "SHOAL_SCOPE_TOKEN": "caller", "CODEX_HOME": str(caller),
                         "ZMX_SESSION": "agent", "HAPPY_SESSION": "session",
                         "TMUX": "/tmp/tmux-501/default,1,0"}
            with patch.dict(os.environ, inherited), patch("sandbox.OUTSIDE_ROOT", Path(root)):
                machine = profile_shoal.profiled_machine("local", sandbox, Path("shoal"))
            env = machine.env
            self.assertFalse(set(inherited) & set(env))
            self.assertEqual(env["SHOAL_PROFILE"], "1")
            self.assertTrue(Path(env["TMUX_TMPDIR"]).is_dir())
            repo = profile_shoal.fixture_repository(machine)
            log = subprocess.run(["git", "-C", str(repo), "log", "--format=%an"], env=env,
                                 capture_output=True, text=True, check=True)
            self.assertEqual(log.stdout, "Shoal Profile\n")
            caller_head = subprocess.run(["git", "-C", str(caller), "rev-parse", "HEAD"],
                                         env=plain, capture_output=True)
            self.assertNotEqual(caller_head.returncode, 0)


if __name__ == "__main__":
    unittest.main()
