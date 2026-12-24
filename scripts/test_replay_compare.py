import os
import subprocess
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

import replay_compare


class TableTests(unittest.TestCase):
    def test_lists_each_number_by_its_path_without_time_series_or_flags(self):
        report = {
            "seconds": 600,
            "usage": {"mean": {"overall": {"cpu": 0.5, "memory": None}}, "series": {"overall": [1]}},
            "waits": {"by_kind": {"command": {"p50": 30}}},
            "flag": True,
        }

        self.assertEqual(dict(replay_compare.metrics(report)), {
            "seconds": 600,
            "usage.mean.overall.cpu": 0.5,
            "waits.by_kind.command.p50": 30,
        })

    def test_shows_each_metric_of_either_report_with_the_difference(self):
        base = {"seconds": 600, "slowdown": {"overall": {"mean": 1.25}}}
        head = {"seconds": 540, "slowdown": {"overall": {"mean": 1.5}}, "makespan": 500}

        lines = replay_compare.table(base, head).splitlines()

        self.assertEqual([line.split() for line in lines], [
            ["metric", "base", "head", "difference"],
            ["seconds", "600", "540", "-60"],
            ["slowdown.overall.mean", "1.250", "1.500", "+0.250"],
            ["makespan", "-", "500", "-"],
        ])

    def test_shows_the_scorecards_before_the_reports(self):
        base = {"replay": {"seconds": 600}}
        head = {"scorecard": {"cpu_busy": 0.5}, "replay": {"seconds": 540}}

        lines = replay_compare.sections(base, head).splitlines()

        self.assertEqual(lines[0], "Scorecard")
        self.assertEqual(lines[2].split(), ["cpu_busy", "-", "0.500", "-"])
        self.assertEqual(lines[4], "Replay")
        self.assertEqual(lines[6].split(), ["seconds", "600", "540", "-60"])


class PolicyTests(unittest.TestCase):
    MACHINE = ["state.db", "--memory-gib", "13"]

    def test_varies_the_machine_and_swap_only_where_the_replay_has_ram(self):
        with_ram = [*self.MACHINE, "--ram-gib", "16", "--swap-gib", "8", "--policies"]

        def names(argv):
            return [name for name, _ in replay_compare.variations(replay_compare.parse(argv))]

        self.assertEqual(names(with_ram), ["as given"])
        self.assertEqual(names([*with_ram, "--vary"]), ["as given", *replay_compare.VARIATIONS])
        self.assertNotIn("no swap", names([*self.MACHINE, "--policies", "--vary"]))

    def test_replays_both_policies_of_this_checkout_with_each_variation(self):
        options = replay_compare.parse([*self.MACHINE, "--policies", "--vary"])
        varied = dict(replay_compare.variations(options))["slower response"]

        command = replay_compare.replay_command(Path("copy.db"), varied)

        self.assertEqual(command[command.index("--policy") + 1], "both")
        self.assertEqual(command[command.index("--delay-seconds") + 1], "30")
        self.assertIsNone(options.delay_seconds)

    def test_refuses_a_base_or_a_variation_that_no_comparison_would_use(self):
        for argv in (["--vary"], ["--policies", "--base", "main"]):
            with self.subTest(argv), patch("sys.stderr"), self.assertRaises(SystemExit):
                replay_compare.parse([*self.MACHINE, *argv])


class ExportTests(unittest.TestCase):
    def test_keeps_only_the_latest_export_with_files_newer_than_their_commit(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            repository, bases = root / "repository", root / "bases"
            env = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1",
                   "GIT_AUTHOR_DATE": "2001-01-01T00:00:00", "GIT_COMMITTER_DATE": "2001-01-01T00:00:00"}
            env = {key: value for key, value in env.items()
                   if key not in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE")}

            def git(*arguments):
                subprocess.run(["git", "-C", str(repository), *arguments], env=env, check=True,
                               capture_output=True)

            repository.mkdir()
            git("init", "-q")
            for content in ("first", "second"):
                (repository / "file").write_text(content)
                git("add", "file")
                git("-c", "user.name=test", "-c", "user.email=test@example.com",
                    "commit", "-q", "-m", content)

            with patch.object(replay_compare, "ROOT", repository), \
                    patch.object(replay_compare, "BASES", bases):
                replay_compare.exported("HEAD~1")
                latest = replay_compare.exported("HEAD")

            self.assertEqual(list(bases.iterdir()), [latest])
            self.assertEqual((latest / "file").read_text(), "second")
            self.assertGreater((latest / "file").stat().st_mtime, time.time() - 600)


if __name__ == "__main__":
    unittest.main()
