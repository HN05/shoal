import json
import os
import tempfile
import unittest
from unittest import mock
from pathlib import Path

import spec_traces as traces


class SpecTracesTests(unittest.TestCase):
    def test_a_corpus_sits_beside_its_spec(self):
        self.assertEqual(str(traces.corpus("crates/agents/specs/executions.qnt")),
                         "crates/agents/specs/traces/executions")

    def test_a_trace_names_the_spec_whose_corpus_holds_it(self):
        self.assertEqual(traces.spec_of("crates/agents/specs/traces/executions/seed-3.itf.json"),
                         "crates/agents/specs/executions.qnt")
        self.assertIsNone(traces.spec_of("crates/agents/specs/executions.qnt"))
        self.assertIsNone(traces.spec_of("crates/agents/traces/executions/seed-3.itf.json"))

    def test_a_normalized_trace_drops_what_changes_between_runs(self):
        written = json.dumps({
            "#meta": {"format": "ITF", "description": "Created on Monday", "timestamp": 1},
            "vars": ["n"],
            "states": [{"#meta": {"index": 0}, "n": 0}, {"#meta": {"index": 1}, "n": 1}],
        })
        again = json.dumps({
            "states": [{"n": 0, "#meta": {"index": 0}}, {"n": 1, "#meta": {"index": 1}}],
            "vars": ["n"],
            "#meta": {"timestamp": 2, "format": "ITF", "description": "Created on Tuesday"},
        })
        normalized = traces.normalized(written)
        self.assertEqual(normalized, traces.normalized(again))
        self.assertEqual(json.loads(normalized)["#meta"], {"format": "ITF"})
        self.assertEqual(len(json.loads(normalized)["states"]), 2)
        self.assertEqual(normalized.count("\n"), 4, normalized)

    def test_the_seeds_of_a_corpus_come_in_order(self):
        with tempfile.TemporaryDirectory() as directory:
            for seed in (12, 3, 7):
                Path(directory, traces.trace_name(seed)).write_text("{}")
            Path(directory, "notes.txt").write_text("")
            self.assertEqual(traces.seeds(directory), [3, 7, 12])

    def test_the_shards_hold_every_seed_once(self):
        chosen = list(range(traces.SHARD * 2 + 1))
        shards = traces.shards(chosen)
        self.assertEqual([len(shard) for shard in shards], [traces.SHARD, traces.SHARD, 1])
        self.assertEqual(sum(shards, []), chosen)

    def test_a_replay_gets_the_variables_cargo_test_sets(self):
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory, "prints-environment")
            binary.write_text("#!/bin/sh\necho 1 passed; env\n")
            binary.chmod(0o755)
            with mock.patch.dict(os.environ):
                os.environ.pop("RUST_MIN_STACK", None)
                _, printed = traces.replay("specs/a.qnt", str(binary), directory)
        self.assertIn("RUST_MIN_STACK=8388608", printed.splitlines())
        self.assertIn(f"{traces.REPLAY_TRACES}={directory}", printed.splitlines())

    def test_a_filter_that_matches_no_test_fails_the_replay(self):
        with tempfile.TemporaryDirectory() as directory:
            for count, passes in ((1, True), (0, False)):
                binary = Path(directory, f"runs-{count}")
                binary.write_text(f"#!/bin/sh\necho 'test result: ok. {count} passed; 0 failed'\n")
                binary.chmod(0o755)
                with self.subTest(count=count):
                    self.assertEqual(traces.replay("specs/a.qnt", str(binary), directory)[0], passes)


if __name__ == "__main__":
    unittest.main()
