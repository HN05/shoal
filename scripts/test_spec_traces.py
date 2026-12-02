import json
import tempfile
import unittest
from pathlib import Path

import spec_traces as traces

WRITTEN = json.dumps({
    "#meta": {"format": "ITF", "source": "spaces.qnt", "description": "Created on Monday",
              "timestamp": 1796251732102},
    "vars": ["st"],
    "states": [{"#meta": {"index": 0}, "st": 0}, {"#meta": {"index": 1}, "st": 1}],
})


class SpecTracesTests(unittest.TestCase):
    def test_the_corpus_sits_beside_the_spec(self):
        self.assertEqual(traces.corpus("crates/daemon/specs/spaces.qnt"),
                         Path("crates/daemon/specs/traces/spaces"))

    def test_a_normalized_trace_drops_what_changes_between_runs(self):
        normalized = traces.normalized(WRITTEN)

        expected = json.loads(WRITTEN)
        del expected["#meta"]["description"], expected["#meta"]["timestamp"]
        self.assertEqual(json.loads(normalized), expected)

    def test_a_normalized_trace_has_a_line_per_state(self):
        lines = traces.normalized(WRITTEN).splitlines()

        self.assertEqual([json.loads(line.rstrip(","))["#meta"]["index"] for line in lines[1:-1]],
                         [0, 1])

    def test_reads_the_seeds_from_the_trace_names(self):
        with tempfile.TemporaryDirectory() as directory:
            for name in ("seed-12.itf.json", "seed-3.itf.json", "notes.txt"):
                (Path(directory) / name).write_text("")

            self.assertEqual(traces.seeds(directory), [3, 12])


if __name__ == "__main__":
    unittest.main()
