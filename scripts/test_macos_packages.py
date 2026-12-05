from pathlib import Path
import tempfile
import unittest

from macos_packages import macos_packages


def package(root, name, directory, files):
    """A `cargo metadata --no-deps` member at *directory* under *root*, holding *files*."""
    for path, text in files.items():
        (root / directory / path).parent.mkdir(parents=True, exist_ok=True)
        (root / directory / path).write_text(text)
    return {"name": name, "id": f"path+file://{root}/{directory}#{name}@0.1.0",
            "manifest_path": str(root / directory / "Cargo.toml")}


class MacosPackagesTests(unittest.TestCase):
    def metadata(self, root):
        packages = [
            package(root, "power", "crates/power", {"src/sleep/iokit.rs": '#[cfg(target_os = "macos")]\n'}),
            package(root, "hub", "crates/hub", {"tests/battery.rs": '#[cfg(target_vendor="apple")]\n'}),
            package(root, "daemon", "crates/daemon", {"src/lib.rs": '#[cfg(target_os = "linux")]\n',
                                                      "README.md": 'target_os = "macos"\n'}),
            # The root package owns only its own src/ and tests/, not the crates below it.
            package(root, "shoal", ".", {"src/main.rs": "fn main() {}\n"}),
        ]
        return {"workspace_members": [package["id"] for package in packages], "packages": packages}

    def test_lists_the_members_with_macos_only_rust_code(self):
        with tempfile.TemporaryDirectory() as root:
            self.assertEqual(macos_packages(self.metadata(Path(root))), ["hub", "power"])

    def test_limits_the_list_to_the_given_packages(self):
        with tempfile.TemporaryDirectory() as root:
            metadata = self.metadata(Path(root))
            self.assertEqual(macos_packages(metadata, {"power", "daemon"}), ["power"])
            self.assertEqual(macos_packages(metadata, set()), [])


if __name__ == "__main__":
    unittest.main()
