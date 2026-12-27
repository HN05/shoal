from pathlib import Path
import subprocess
import tempfile
import unittest

import affected_packages as affected
from affected_packages import ALL, Workspace
import isolated_git


def package(name, directory, *dependencies):
    """A `cargo metadata --no-deps` package at *directory* under /work, with
    (name, kind) path dependencies."""
    return {
        "name": name,
        "id": f"path+file:///work/{directory}#{name}@0.1.0",
        "manifest_path": f"/work/{directory}/Cargo.toml".replace("/./", "/"),
        "dependencies": [{"name": dependency, "kind": kind, "path": f"/work/crates/{dependency}"}
                         for dependency, kind in dependencies]
        + [{"name": "serde", "kind": None}],
    }


PACKAGES = [
    package("shoal", ".", ("cli", None), ("daemon", None), ("core", "dev")),
    package("cli", "crates/cli", ("core", None)),
    package("daemon", "crates/daemon", ("core", None)),
    package("core", "crates/core", ("time", None)),
    package("time", "crates/time"),
    package("proxy", "crates/proxy", ("time", "dev")),
]
WORKSPACE = Workspace.from_metadata({
    "workspace_root": "/work",
    "workspace_members": [package["id"] for package in PACKAGES],
    "packages": PACKAGES,
})


class AffectedPackagesTests(unittest.TestCase):
    def test_a_changed_package_selects_itself_and_every_package_above_it(self):
        self.assertEqual(WORKSPACE.affected(["crates/cli/src/lib.rs"]), ["cli", "shoal"])
        self.assertEqual(WORKSPACE.affected(["crates/core/Cargo.toml"]),
                         ["cli", "core", "daemon", "shoal"])
        # A dev dependency counts: its dependent's tests build it.
        self.assertEqual(WORKSPACE.affected(["crates/proxy/src/lib.rs", "crates/daemon/x.md"]),
                         ["daemon", "proxy", "shoal"])

    def test_a_dev_dependent_is_followed_only_when_it_is_also_built_from_the_change(self):
        packages = [
            package("base", "crates/base"),
            package("middle", "crates/middle", ("base", None)),
            package("tested", "crates/tested", ("base", "dev")),
            package("above-tested", "crates/above-tested", ("tested", None)),
            package("middle-tested", "crates/middle-tested", ("middle", "dev")),
            package("both", "crates/both", ("base", "dev"), ("middle", "build")),
            package("above-both", "crates/above-both", ("both", None)),
        ]
        workspace = Workspace.from_metadata({
            "workspace_root": "/work",
            "workspace_members": [package["id"] for package in packages],
            "packages": packages,
        })
        self.assertEqual(workspace.affected(["crates/base/src/lib.rs"]),
                         ["above-both", "base", "both", "middle", "middle-tested", "tested"])

    def test_the_root_package_owns_only_its_sources_and_tests(self):
        self.assertEqual(WORKSPACE.affected(["src/main.rs"]), ["shoal"])
        self.assertEqual(WORKSPACE.affected(["tests/fixtures/forge.py"]), ["shoal"])
        self.assertEqual(WORKSPACE.affected(["README.md", "docs/reference/agents.md", "scripts/demo.py",
                                             ".forgejo/workflows/flaky.yml", "crates/README"]),
                         [])

    def test_a_workspace_input_selects_every_package(self):
        for path in ("Cargo.lock", ".config/nextest.toml", ".forgejo/workflows/ci.yml",
                     ".forgejo/scripts/rustc-checksums.sh", "scripts/affected_packages.py"):
            with self.subTest(path=path):
                self.assertEqual(WORKSPACE.affected(["docs/design/overview.md", path]), ALL)
        self.assertEqual(WORKSPACE.affected([".config.toml"]), [])

    def test_a_change_every_package_depends_on_selects_all(self):
        self.assertEqual(WORKSPACE.affected(["crates/time/src/lib.rs"]), ALL)


# The cli crate's code runs only in the integration tests' `hub` module, and
# the proxy's in none.
MODULES = {"cli": ["hub"], "proxy": []}


class IntegrationModulesTests(unittest.TestCase):
    def modules(self, *paths):
        return WORKSPACE.integration_modules(list(paths), MODULES)

    def test_a_listed_crate_runs_its_modules_and_a_changed_test_file_its_own(self):
        self.assertEqual(self.modules("crates/cli/src/lib.rs"), ["hub"])
        self.assertEqual(self.modules("tests/integration/workspaces/start.rs",
                                      "tests/integration/forge.rs"), ["forge", "workspaces"])
        self.assertEqual(self.modules("crates/proxy/src/lib.rs"), [])
        self.assertEqual(self.modules("crates/cli/src/lib.rs", "tests/integration/hub/pool.rs"),
                         ["hub"])

    def test_any_other_change_to_what_the_tests_run_runs_every_module(self):
        for path in ("crates/daemon/src/lib.rs", "crates/core/src/lib.rs", "src/main.rs",
                     "tests/integration/main.rs", "tests/integration/support/wait.rs",
                     "tests/fixtures/forge.py", "Cargo.lock"):
            with self.subTest(path=path):
                self.assertIsNone(self.modules("crates/cli/src/lib.rs", path))

    def test_a_change_the_root_package_does_not_build_from_leaves_the_modules_alone(self):
        self.assertEqual(self.modules("docs/design/overview.md"), [])


class NextestFilterTests(unittest.TestCase):
    def filter(self, *paths):
        return WORKSPACE.nextest_filter(list(paths), MODULES)

    def test_the_root_package_runs_only_the_selected_modules_of_its_integration_binary(self):
        self.assertEqual(
            self.filter("crates/cli/src/lib.rs"),
            "package(=cli) | (package(=shoal) & (!binary(=integration) | test(/^(hub)::/)))")
        self.assertEqual(self.filter("crates/proxy/src/lib.rs"), "package(=proxy)")

    def test_every_module_runs_with_the_affected_packages_otherwise(self):
        self.assertEqual(self.filter("crates/daemon/src/lib.rs"),
                         "package(=daemon) | package(=shoal)")
        self.assertEqual(self.filter("crates/time/src/lib.rs"), ALL)
        self.assertEqual(self.filter("docs/design/overview.md"), "")


class DoctestTests(unittest.TestCase):
    def test_a_doc_comment_rust_block_is_a_doctest(self):
        for info in ("", "rust", "compile_fail,E0624", "no_run", "should_panic edition2024",
                     "rust,unknown", "ignore-windows"):
            with self.subTest(info=info):
                self.assertTrue(affected.holds_doctest(f"/// ```{info}\n/// f();\n/// ```\n"))
        self.assertTrue(affected.holds_doctest("    //! ```\n    //! f();\n    //! ```\n"))
        self.assertTrue(affected.holds_doctest("/// ~~~\n/// f();\n/// ~~~\n"))

    def test_ignored_and_other_language_blocks_and_closing_fences_are_not(self):
        for info in ("text", "ignore", "rust,ignore", "toml", "sh"):
            with self.subTest(info=info):
                self.assertFalse(affected.holds_doctest(f"/// ```{info}\n/// ```\n"))
        self.assertFalse(affected.holds_doctest("let fence = \"```\";\n// ```\n"))

    def test_only_affected_packages_with_a_doctest_are_listed(self):
        with tempfile.TemporaryDirectory() as root:
            for directory, source in (("crates/core", "/// ```\n/// f();\n/// ```\n"),
                                      ("crates/cli", "/// ```text\n/// ```\n")):
                (Path(root) / directory / "src").mkdir(parents=True)
                (Path(root) / directory / "src/lib.rs").write_text(source)
            self.assertEqual(affected.doctested(WORKSPACE, ["cli", "core", "time"], Path(root)),
                             ["core"])


LOCK = """version = 4

[[package]]
name = "cli"
version = "0.1.0"
dependencies = [{cli}]

[[package]]
name = "core"
version = "0.1.0"
dependencies = [{core}]

[[package]]
name = "serde"
version = "{serde}"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "00"
"""


def lockfile(cli='"serde"', core="", serde="1.0.0"):
    return LOCK.format(cli=cli, core=core, serde=serde)


class LockfileTests(unittest.TestCase):
    PATHS = ["Cargo.lock", "crates/cli/Cargo.toml"]

    def without_member_edit(self, before, after):
        return affected.without_member_lockfile_edit(self.PATHS, before, after)

    def test_an_edit_between_members_drops_the_lockfile(self):
        for dependencies in ('"core", "serde"', '"core 0.1.0", "serde"'):
            with self.subTest(dependencies=dependencies):
                self.assertEqual(self.without_member_edit(lockfile(), lockfile(cli=dependencies)),
                                 ["crates/cli/Cargo.toml"])

    def test_a_changed_external_package_keeps_it(self):
        self.assertEqual(self.without_member_edit(lockfile(), lockfile(serde="1.0.1")), self.PATHS)

    def test_a_member_that_starts_or_stops_using_a_locked_package_keeps_it(self):
        one, both = lockfile(), lockfile(core='"serde"')
        self.assertEqual(self.without_member_edit(one, both), self.PATHS)
        self.assertEqual(self.without_member_edit(both, one), self.PATHS)

    def test_a_lockfile_missing_on_either_side_keeps_it(self):
        self.assertEqual(self.without_member_edit(None, lockfile()), self.PATHS)
        self.assertEqual(self.without_member_edit(lockfile(), None), self.PATHS)


class ChangedPathsTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.repository = self.root / "repository"
        self.environment = isolated_git.environment(self.root)
        self.repository.mkdir()
        self.git("init", "-q", "-b", "main")
        for name, value in (("user.name", "Test"), ("user.email", "test@example.com")):
            self.git("config", name, value)

    def git(self, *arguments):
        return subprocess.run(["git", "-C", str(self.repository), *arguments], check=True,
                              env=self.environment, capture_output=True, text=True).stdout

    def commit(self, path, contents="contents\n"):
        (self.repository / path).parent.mkdir(parents=True, exist_ok=True)
        (self.repository / path).write_text(contents)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", f"Change {path}")

    def changed_paths(self, base):
        return affected.changed_paths(base, cwd=self.repository, env=self.environment)

    def build_changes(self, base):
        return affected.build_changes(base, cwd=self.repository, env=self.environment)

    def test_lists_the_branch_changes_since_the_merge_base_with_both_names_of_a_rename(self):
        self.commit("crates/cli/data.md")
        self.git("checkout", "-q", "-b", "topic")
        (self.repository / "docs").mkdir()
        self.git("mv", "crates/cli/data.md", "docs/data.md")
        self.git("commit", "-q", "-m", "Move the data")
        self.commit("src/main.rs")
        self.git("checkout", "-q", "main")
        self.commit("crates/daemon/src/lib.rs")
        self.git("checkout", "-q", "topic")
        self.assertEqual(sorted(self.changed_paths("main")),
                         ["crates/cli/data.md", "docs/data.md", "src/main.rs"])

    def test_a_base_without_a_merge_base_reports_none(self):
        self.commit("src/main.rs")
        self.assertIsNone(self.changed_paths("0" * 40))
        self.assertIsNone(self.build_changes("0" * 40))

    def test_a_lockfile_edit_counts_as_a_build_change_only_beyond_the_members(self):
        self.commit("Cargo.lock", lockfile())
        self.git("checkout", "-q", "-b", "topic")
        self.commit("crates/cli/Cargo.toml")
        self.commit("Cargo.lock", lockfile(cli='"core", "serde"'))
        # An uncommitted edit is no part of the branch's commits.
        (self.repository / "Cargo.lock").write_text(lockfile(serde="1.0.1"))
        self.assertEqual(self.build_changes("main"), ["crates/cli/Cargo.toml"])
        self.commit("Cargo.lock", lockfile(serde="1.0.1"))
        self.assertEqual(self.build_changes("main"), ["Cargo.lock", "crates/cli/Cargo.toml"])


if __name__ == "__main__":
    unittest.main()
