import unittest

import check_specs as check
from affected_packages import ALL
from test_affected_packages import WORKSPACE

FILES = {
    "crates/daemon/specs/spaces.qnt": "",
    "crates/core/specs/presence.qnt": "",
    "crates/time/specs/clock.qnt": "",
}


class CheckSpecsTests(unittest.TestCase):
    def test_selects_the_specs_of_the_affected_packages(self):
        self.assertEqual(check.selected(WORKSPACE, ["cli", "core", "daemon"], FILES),
                         ["crates/core/specs/presence.qnt", "crates/daemon/specs/spaces.qnt"])

    def test_selects_every_spec_when_every_package_is_affected(self):
        self.assertEqual(check.selected(WORKSPACE, ALL, FILES), sorted(FILES))

    def test_a_spec_with_tests_and_invariants_is_tested_and_simulated(self):
        text = "module spaces {\n  val invariants = true\n  run startsTest = init\n}\n"
        self.assertEqual([command[1] for command in check.commands("spaces.qnt", text)],
                         ["typecheck", "test", "run"])

    def test_a_module_without_tests_or_invariants_is_only_typechecked(self):
        text = "module presence {\n  // run notATest\n  pure def isLive(p) = true\n}\n"
        self.assertEqual(check.commands("presence.qnt", text), [["quint", "typecheck", "presence.qnt"]])


if __name__ == "__main__":
    unittest.main()
