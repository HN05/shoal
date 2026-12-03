import unittest

import check_spec_imports as check
from check_crate_dependencies import declared_dependencies
from test_affected_packages import PACKAGES, WORKSPACE

DECLARED = declared_dependencies({
    "workspace_root": "/work",
    "workspace_members": [package["id"] for package in PACKAGES],
    "packages": PACKAGES,
})


def importing(*targets):
    return "\n".join(f'  import {target.split("/")[-1]}.* from "{target}"' for target in targets)


def paths(problems):
    return [path for path, _problem in problems]


class CheckSpecImportsTests(unittest.TestCase):
    def test_a_spec_imports_its_own_packages_and_its_dependencies_specs(self):
        files = {
            "crates/daemon/specs/spaces.qnt":
                importing("removal", "../../core/specs/presence"),
            "crates/daemon/specs/removal.qnt": "",
            "crates/core/specs/presence.qnt": importing("../../time/specs/clock"),
            "crates/time/specs/clock.qnt": "",
        }
        self.assertEqual(check.problems(WORKSPACE, DECLARED, files), [])

    def test_importing_a_spec_of_a_package_it_does_not_depend_on_fails(self):
        files = {
            "crates/daemon/specs/spaces.qnt": importing("../../time/specs/clock"),
            "crates/time/specs/clock.qnt": "",
        }
        self.assertEqual(paths(check.problems(WORKSPACE, DECLARED, files)),
                         ["crates/daemon/specs/spaces.qnt"])

    def test_an_import_across_lines_is_checked(self):
        files = {
            "crates/daemon/specs/spaces.qnt": 'import clock.*\n  from "../../time/specs/clock"',
            "crates/time/specs/clock.qnt": "",
        }
        self.assertEqual(paths(check.problems(WORKSPACE, DECLARED, files)),
                         ["crates/daemon/specs/spaces.qnt"])

    def test_an_import_with_string_arguments_is_checked(self):
        files = {
            "crates/daemon/specs/spaces.qnt":
                'import clock(NAME = "m1") as c from "../../time/specs/clock"',
            "crates/time/specs/clock.qnt": "",
        }
        self.assertEqual(paths(check.problems(WORKSPACE, DECLARED, files)),
                         ["crates/daemon/specs/spaces.qnt"])

    def test_a_dev_dependency_allows_no_import(self):
        files = {
            "crates/proxy/specs/relay.qnt": importing("../../time/specs/clock"),
            "crates/time/specs/clock.qnt": "",
        }
        self.assertEqual(paths(check.problems(WORKSPACE, DECLARED, files)),
                         ["crates/proxy/specs/relay.qnt"])

    def test_importing_a_file_outside_a_packages_specs_fails(self):
        files = {"crates/daemon/specs/spaces.qnt": importing("../src/model")}
        self.assertEqual(paths(check.problems(WORKSPACE, DECLARED, files)),
                         ["crates/daemon/specs/spaces.qnt"])

    def test_a_quint_file_outside_a_packages_specs_fails(self):
        files = {
            "specs/spaces.qnt": "",
            "crates/daemon/src/spaces.qnt": "",
            "crates/daemon/specs/nested/removal.qnt": "",
        }
        self.assertEqual(paths(check.problems(WORKSPACE, DECLARED, files)),
                         ["crates/daemon/src/spaces.qnt", "specs/spaces.qnt"])


if __name__ == "__main__":
    unittest.main()
