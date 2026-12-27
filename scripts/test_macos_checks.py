from pathlib import Path
import tempfile
import unittest

from affected_packages import Workspace
from macos_checks import PYTHON_TESTS, macos_packages, steps, touches_macos


def package(root, name, directory, files, *dependencies):
    """A `cargo metadata --no-deps` member at *directory* under *root*, holding *files*."""
    for path, text in files.items():
        (root / directory / path).parent.mkdir(parents=True, exist_ok=True)
        (root / directory / path).write_text(text)
    return {"name": name, "id": f"path+file://{root}/{directory}#{name}@0.1.0",
            "manifest_path": str(root / directory / "Cargo.toml"),
            "dependencies": [{"name": dependency, "kind": None, "path": str(root / "crates" / dependency)}
                             for dependency in dependencies]}


SOURCES = {
    "crates/power/src/lib.rs": "mod presence;\n",
    "crates/power/src/presence.rs": '#[cfg(target_os = "macos")]\n#[allow(unused)]\npub(crate) mod iokit;\n'
                                    '#[cfg(not(target_os = "macos"))]\nmod other;\nmod readings;\n',
    "crates/power/src/presence/iokit.rs": "#[cfg(test)]\nmod tests;\n",
    "crates/power/src/presence/iokit/tests.rs": "fn test() {}\n",
    "crates/power/src/presence/other.rs": "fn other() {}\n",
    "crates/power/src/presence/readings.rs": "fn read() {}\n",
    "crates/hub/src/battery.rs": '#[cfg(target_vendor="apple")]\nmod iokit {}\n',
}


def read(path):
    return SOURCES.get(path)


class TouchesMacosTests(unittest.TestCase):
    def test_a_file_that_names_macos_or_sits_in_a_macos_module(self):
        for path in ("crates/power/src/presence.rs", "crates/power/src/presence/iokit.rs",
                     "crates/power/src/presence/iokit/tests.rs", "crates/hub/src/battery.rs"):
            with self.subTest(path):
                self.assertTrue(touches_macos(path, read))

    def test_not_other_modules_files_or_removed_paths(self):
        for path in ("crates/power/src/presence/other.rs", "crates/power/src/presence/readings.rs",
                     "crates/power/src/lib.rs", "crates/power/README.md", "crates/power/src/gone.rs"):
            with self.subTest(path):
                self.assertFalse(touches_macos(path, read))


class StepsTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        root = Path(directory.name)
        packages = [
            package(root, "ids", "crates/ids", {"src/lib.rs": "pub struct Id;\n"}),
            package(root, "power", "crates/power", {"src/sleep.rs": '#[cfg(target_os = "macos")]\nmod iokit;\n'},
                    "ids"),
            package(root, "text", "crates/text", {"src/lib.rs": '#[cfg(target_os = "linux")]\nfn f() {}\n',
                                                 "README.md": 'target_os = "macos"\n'}),
            # The root package owns only its own src/ and tests/, not the crates below it.
            package(root, "shoal", ".", {"src/main.rs": "fn main() {}\n"}, "power"),
        ]
        self.metadata = {"workspace_root": str(root), "packages": packages,
                         "workspace_members": [package["id"] for package in packages]}
        self.workspace = Workspace.from_metadata(self.metadata)
        self.macos = macos_packages(self.metadata)

    def steps(self, *paths, macos_code=()):
        return steps(self.workspace, self.macos, list(paths), lambda path: path in macos_code)

    def test_packages_with_macos_code(self):
        self.assertEqual(self.macos, ["power"])

    def test_no_base_runs_every_step(self):
        self.assertEqual(steps(self.workspace, self.macos, None, lambda path: False),
                         ["build", "test package(=power)", PYTHON_TESTS])

    def test_a_change_to_the_python_package_or_what_generates_it_runs_its_tests(self):
        for path in ("crates/shoal-cli/src/cli/python_package/shoal/_runtime.py",
                     "crates/shoal-cli/tests/pins/error.schema.json",
                     "crates/shoal-bindings/openrpc.json"):
            with self.subTest(path):
                self.assertEqual(self.steps(path), ["build", PYTHON_TESTS])
                self.assertEqual(self.steps(path, "crates/ids/src/lib.rs"), ["build", PYTHON_TESTS])

    def test_a_change_no_macos_package_reaches_runs_nothing(self):
        self.assertEqual(self.steps("crates/text/src/lib.rs", "docs/ci.md"), [])

    def test_a_change_a_macos_package_depends_on_is_checked(self):
        self.assertEqual(self.steps("crates/ids/src/lib.rs"), ["check"])

    def test_a_dependency_change_is_built_rather_than_checked(self):
        for path in ("Cargo.lock", "crates/ids/Cargo.toml", ".cargo/config.toml"):
            with self.subTest(path):
                self.assertEqual(self.steps(path), ["build"])

    def test_changed_macos_code_is_built_and_its_package_tested(self):
        self.assertEqual(self.steps("crates/power/src/sleep/iokit.rs", "crates/ids/src/lib.rs",
                                    macos_code={"crates/power/src/sleep/iokit.rs"}),
                         ["build", "test package(=power)"])


if __name__ == "__main__":
    unittest.main()
