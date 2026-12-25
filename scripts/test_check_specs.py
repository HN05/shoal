import unittest
from unittest import mock

import check_specs as check

FILES = {
    "crates/daemon/specs/spaces.qnt": 'module spaces {\n  import presence.* from "../../core/specs/presence"\n}\n',
    "crates/core/specs/presence.qnt": 'module presence {\n  import clock.* from "../../time/specs/clock"\n}\n',
    "crates/time/specs/clock.qnt": "module clock {}\n",
    "crates/hub/specs/handovers.qnt": "module handovers {}\n",
}


def selected(changed, files):
    return sorted(check.samples(changed, files, brief=False))


def commands(path, text):
    return check.commands(path, text, traces=50)


class CheckSpecsTests(unittest.TestCase):
    def test_a_changed_spec_selects_itself_and_every_spec_that_imports_it(self):
        self.assertEqual(selected(["crates/time/specs/clock.qnt"], FILES),
                         ["crates/core/specs/presence.qnt", "crates/daemon/specs/spaces.qnt",
                          "crates/time/specs/clock.qnt"])

    def test_a_changed_trace_selects_its_spec_and_every_spec_that_imports_it(self):
        changed = ["crates/core/specs/traces/presence/seed-3.itf.json"]
        self.assertEqual(selected(changed, FILES),
                         ["crates/core/specs/presence.qnt", "crates/daemon/specs/spaces.qnt"])

    def test_a_change_outside_the_specs_selects_none(self):
        self.assertEqual(selected(["crates/daemon/src/lib.rs", "Cargo.lock"], FILES), [])

    def test_a_change_of_the_workflow_or_the_check_selects_every_spec(self):
        for path in check.CHECK_INPUTS:
            with self.subTest(path=path):
                self.assertEqual(selected([path], FILES), sorted(FILES))

    def test_no_base_selects_every_spec(self):
        self.assertEqual(selected(None, FILES), sorted(FILES))

    def test_reads_each_import_form_relative_to_the_importer(self):
        text = '\n'.join([
            'module spaces {',
            '  import presence.* from "../../core/specs/presence"',
            '  import removal(Removal) as r from "./removal"',
            '  import clock.*',
            '    from "../../time/specs/clock"',
            '  import queue(NAME = "from", URL = "http://x") as q from "./queue"',
            '  // import ignored.* from "ignored"',
            '  /* import hidden.*',
            '     from "hidden" */',
            '}',
        ])
        self.assertEqual(check.imports("crates/daemon/specs/spaces.qnt", text),
                         ["crates/core/specs/presence.qnt", "crates/daemon/specs/removal.qnt",
                          "crates/time/specs/clock.qnt", "crates/daemon/specs/queue.qnt"])

    def test_a_spec_with_tests_and_invariants_is_tested_and_simulated(self):
        text = "module spaces {\n  val invariants = true\n  run startsTest = init\n}\n"
        self.assertEqual([command[1] for command in commands("spaces.qnt", text)],
                         ["test", "run"])

    def test_a_simulation_uses_one_worker_even_for_a_single_spec(self):
        [run] = commands("spaces.qnt", "val invariants = true")
        self.assertEqual(run[run.index("--n-threads") + 1], "1")

    def test_a_spec_runs_its_own_tests_without_those_it_imports(self):
        text = ("module spaces {\n  import moves as M from \"./moves\"\n"
                "  run startsTest = init\n  run endsTest = init\n}\n")
        [command] = commands("spaces.qnt", text)
        self.assertEqual(command[command.index("--match") + 1], "^(startsTest|endsTest)$")

    def test_a_changed_spec_gets_the_full_simulation_and_the_rest_a_brief_one(self):
        planned = check.samples(["scripts/check_specs.py", "crates/core/specs/presence.qnt"],
                                FILES, brief=False)
        self.assertEqual(planned, {
            "crates/core/specs/presence.qnt": check.SAMPLES,
            "crates/daemon/specs/spaces.qnt": check.SAMPLES,
            "crates/time/specs/clock.qnt": check.BRIEF_SAMPLES,
            "crates/hub/specs/handovers.qnt": check.BRIEF_SAMPLES,
        })

    def test_without_a_base_every_spec_gets_the_simulation_asked_for(self):
        self.assertEqual(set(check.samples(None, FILES, brief=False).values()), {check.SAMPLES})
        self.assertEqual(set(check.samples(None, FILES, brief=True).values()),
                         {check.BRIEF_SAMPLES})

    def test_a_module_without_tests_or_invariants_is_only_typechecked(self):
        text = "module presence {\n  // run notATest\n  pure def isLive(p) = true\n}\n"
        self.assertEqual(commands("presence.qnt", text), [["quint", "typecheck", "presence.qnt"]])

    def test_a_corpus_quint_cannot_write_fails_its_spec_alone(self):
        def stale(path):
            if path == "crates/hub/specs/handovers.qnt":
                raise RuntimeError("quint rejects the spec")
            return []

        planned = {"crates/hub/specs/handovers.qnt": 1, "crates/time/specs/clock.qnt": 1}
        with (mock.patch.object(check, "stale", stale),
              mock.patch.object(check, "run", lambda command: (True, "checked"))):
            results = check.check(planned, FILES)
        self.assertEqual({path: passed for path, (passed, _) in results.items()},
                         {"crates/hub/specs/handovers.qnt": False,
                          "crates/time/specs/clock.qnt": True})
        self.assertIn("quint rejects the spec", results["crates/hub/specs/handovers.qnt"][1])
        self.assertIn("checked", results["crates/hub/specs/handovers.qnt"][1])


if __name__ == "__main__":
    unittest.main()
