import unittest

from affected_packages import Workspace
from crates_checks import job_steps, steps, wasm_packages, without_member_lockfile_edit
from test_affected_packages import package


def marked(name, value=True):
    marked = package(name, f"crates/{name}", ("ids", None))
    marked["metadata"] = {"shoal": {"wasm32": value}}
    return marked


PACKAGES = [
    package("ids", "crates/ids"),
    package("quay", "crates/quay"),
    package("shoal-daemon-base", "crates/shoal-daemon-base", ("ids", None)),
    marked("web"),
    marked("odd", "yes"),
    package("shoal", ".", ("shoal-daemon-base", None), ("web", None)),
]
METADATA = {"workspace_root": "/work", "workspace_members": [package["id"] for package in PACKAGES],
            "packages": PACKAGES + [marked("vendored")]}
WORKSPACE = Workspace.from_metadata(METADATA)
WASM = wasm_packages(METADATA)
MUSL_TESTS = ["ownership", "allocator shoal", "allocator quay"]
EVERY_CHECK = [
    "check ids", "check odd", "check quay", "check shoal", "check shoal-daemon-base", "check web",
    "check-tests ids", "check-tests odd", "check-tests quay", "check-tests shoal",
    "check-tests shoal-daemon-base", "check-tests web", "wasm web",
]


def pull_request(*paths):
    return steps(WORKSPACE, WASM, list(paths), pull_request=True)


def push(*paths):
    return steps(WORKSPACE, WASM, list(paths), pull_request=False)


class WasmPackagesTests(unittest.TestCase):
    def test_lists_the_members_marked_true(self):
        self.assertEqual(WASM, ["web"])


class StepsTests(unittest.TestCase):
    def test_no_base_runs_every_step(self):
        for mode in (True, False):
            with self.subTest(pull_request=mode):
                self.assertEqual(steps(WORKSPACE, WASM, None, mode),
                                 EVERY_CHECK + MUSL_TESTS)

    def test_a_change_to_the_job_runs_every_step(self):
        self.assertEqual(pull_request(".forgejo/workflows/ci.yml"),
                         EVERY_CHECK + MUSL_TESTS)

    def test_a_pull_request_checks_only_the_packages_it_changes(self):
        self.assertEqual(pull_request("crates/ids/src/lib.rs", "crates/web/Cargo.toml", "docs/ci.md"),
                         ["check ids", "check web", "check-tests ids", "check-tests web", "wasm web"])

    def test_a_pull_request_checks_the_wasm_packages_it_reaches(self):
        self.assertEqual(pull_request("crates/ids/src/lib.rs"),
                         ["check ids", "check-tests ids", "wasm web"])

    def test_test_only_changes_check_test_targets_once_per_package(self):
        self.assertEqual(pull_request("crates/ids/src/a/tests.rs", "crates/ids/src/a/tests/b.rs",
                                      "crates/web/tests/web.rs", "tests/integration/hub.rs"),
                         ["check-tests ids", "check-tests shoal", "check-tests web"])

    def test_a_pull_request_that_changes_no_package_runs_nothing(self):
        self.assertEqual(pull_request("docs/ci.md", "scripts/check_libc.py"), [])

    def test_a_push_checks_every_package(self):
        self.assertEqual(push("docs/ci.md"), EVERY_CHECK)

    def test_dependencies_check_every_package_and_test_on_a_push_alone(self):
        for path in ("Cargo.toml", "Cargo.lock", ".cargo/config.toml"):
            with self.subTest(path):
                self.assertEqual(pull_request(path), EVERY_CHECK)
                self.assertEqual(push(path), EVERY_CHECK + MUSL_TESTS)

    def test_the_tested_code_runs_its_musl_test(self):
        self.assertEqual(pull_request("crates/shoal-daemon-base/src/ownership/tests.rs"),
                         ["check-tests shoal-daemon-base", "ownership"])
        self.assertEqual(pull_request("src/main.rs"), ["check shoal", "check-tests shoal", "allocator shoal"])
        self.assertEqual(pull_request("crates/quay/src/main.rs"),
                         ["check quay", "check-tests quay", "allocator quay"])
        self.assertEqual(push("crates/shoal-daemon-base/src/ownership.rs"), EVERY_CHECK + ["ownership"])


class JobStepsTests(unittest.TestCase):
    def test_the_musl_tests_go_to_their_own_job(self):
        chosen = ["check ids", "wasm web", "ownership", "allocator quay"]
        self.assertEqual(job_steps(chosen, musl_tests=False), ["check ids", "wasm web"])
        self.assertEqual(job_steps(chosen, musl_tests=True), ["ownership", "allocator quay"])


LOCK = """version = 4

[[package]]
name = "ids"
version = "0.1.0"
{dependencies}
[[package]]
name = "serde"
version = "{serde}"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "00"
"""


def lockfile(serde="1.0.0", dependencies=""):
    return LOCK.format(serde=serde, dependencies=dependencies)


class LockfileTests(unittest.TestCase):
    PATHS = ["Cargo.lock", "crates/ids/Cargo.toml"]

    def test_an_edit_of_members_alone_drops_the_lockfile(self):
        after = lockfile(dependencies='dependencies = ["serde"]\n')
        self.assertEqual(without_member_lockfile_edit(self.PATHS, lockfile(), after),
                         ["crates/ids/Cargo.toml"])

    def test_a_change_of_external_packages_keeps_it(self):
        self.assertEqual(without_member_lockfile_edit(self.PATHS, lockfile(), lockfile(serde="1.0.1")),
                         self.PATHS)

    def test_a_lockfile_missing_on_either_side_keeps_it(self):
        self.assertEqual(without_member_lockfile_edit(self.PATHS, None, lockfile()), self.PATHS)


if __name__ == "__main__":
    unittest.main()
