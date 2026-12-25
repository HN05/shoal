import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import unittest
from unittest import mock

import quint_traces

# An evaluator that answers with the simulation it was asked for.
EVALUATOR = """#!/bin/sh
printf 'progress\\n{"status": "%s", "bestTraces": [%s]}\\n' "${STATUS:-ok}" "$(cat)"
"""


class QuintTracesTests(unittest.TestCase):
    def test_workers_respect_the_process_cpu_set(self):
        with (mock.patch.object(os, "sched_getaffinity", return_value={3, 6}, create=True),
              mock.patch.object(os, "cpu_count", return_value=16)):
            self.assertEqual(quint_traces.workers(), 2)

    def test_seeds_stay_on_the_batch_worker(self):
        worker = threading.current_thread()

        def run(*args, **kwargs):
            self.assertIs(threading.current_thread(), worker)
            return subprocess.CompletedProcess(args, 0, '{"status":"ok","bestTraces":[]}')

        with (mock.patch("sys.stdin", io.StringIO("{}")), mock.patch("sys.stdout", io.StringIO()),
              mock.patch.object(subprocess, "run", run)):
            quint_traces.evaluate("evaluator", [7, 3], [])

    def evaluate(self, seeds, **environment):
        """The outcome of the batch home's evaluator for *seeds*."""
        with tempfile.TemporaryDirectory() as directory:
            home, batch = Path(directory, "home"), Path(directory, "batch")
            evaluator = home / "rust-evaluator-v1" / "quint_evaluator"
            evaluator.parent.mkdir(parents=True)
            evaluator.write_text(EVALUATOR)
            evaluator.chmod(0o755)
            batch.mkdir()
            quint_traces.batch_home(home, seeds, batch)
            ran = subprocess.run(
                [batch / "rust-evaluator-v1" / "quint_evaluator", "simulate-from-stdin"],
                input=json.dumps({"parsed": {"main": "spec"}, "seed": None, "nruns": 9}),
                env={**os.environ, **environment}, check=True, stdout=subprocess.PIPE, text=True)
            return json.loads(ran.stdout)

    def test_the_evaluator_simulates_one_trace_of_each_seed_in_order(self):
        traces = self.evaluate([7, 3, 2**60 + 1])["bestTraces"]
        self.assertEqual([trace["seed"] for trace in traces], [7, 3, 2**60 + 1])
        for trace in traces:
            self.assertEqual((trace["nruns"], trace["ntraces"], trace["parsed"]),
                             (1, 1, {"main": "spec"}))

    def test_a_violation_is_the_whole_outcome(self):
        outcome = self.evaluate([7, 3], STATUS="violation")
        self.assertEqual(outcome["status"], "violation")
        self.assertEqual([trace["seed"] for trace in outcome["bestTraces"]], [7])

    def test_a_home_without_an_evaluator_is_refused(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaisesRegex(RuntimeError, "QUINT_HOME"):
                quint_traces.batch_home(Path(directory), [1], Path(directory))


if __name__ == "__main__":
    unittest.main()
