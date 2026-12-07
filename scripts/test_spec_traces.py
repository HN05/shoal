import json
import tempfile
import unittest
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


if __name__ == "__main__":
    unittest.main()
