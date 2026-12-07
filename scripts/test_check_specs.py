import unittest

import check_specs as check

FILES = {
    "crates/daemon/specs/spaces.qnt": 'module spaces {\n  import presence.* from "../../core/specs/presence"\n}\n',
    "crates/core/specs/presence.qnt": 'module presence {\n  import clock.* from "../../time/specs/clock"\n}\n',
    "crates/time/specs/clock.qnt": "module clock {}\n",
    "crates/hub/specs/handovers.qnt": "module handovers {}\n",
}


class CheckSpecsTests(unittest.TestCase):
    def test_a_changed_spec_selects_itself_and_every_spec_that_imports_it(self):
        self.assertEqual(check.selected(["crates/time/specs/clock.qnt"], FILES),
                         ["crates/core/specs/presence.qnt", "crates/daemon/specs/spaces.qnt",
                          "crates/time/specs/clock.qnt"])

    def test_a_changed_trace_selects_its_spec_and_every_spec_that_imports_it(self):
        changed = ["crates/core/specs/traces/presence/seed-3.itf.json"]
        self.assertEqual(check.selected(changed, FILES),
                         ["crates/core/specs/presence.qnt", "crates/daemon/specs/spaces.qnt"])

    def test_a_change_outside_the_specs_selects_none(self):
        self.assertEqual(check.selected(["crates/daemon/src/lib.rs", "Cargo.lock"], FILES), [])

    def test_a_change_of_the_workflow_or_the_check_selects_every_spec(self):
        for path in check.CHECK_INPUTS:
            with self.subTest(path=path):
                self.assertEqual(check.selected([path], FILES), sorted(FILES))

    def test_no_base_selects_every_spec(self):
        self.assertEqual(check.selected(None, FILES), sorted(FILES))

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
        self.assertEqual([command[1] for command in check.commands("spaces.qnt", text)],
                         ["typecheck", "test", "run"])

    def test_a_module_without_tests_or_invariants_is_only_typechecked(self):
        text = "module presence {\n  // run notATest\n  pure def isLive(p) = true\n}\n"
        self.assertEqual(check.commands("presence.qnt", text), [["quint", "typecheck", "presence.qnt"]])


if __name__ == "__main__":
    unittest.main()
