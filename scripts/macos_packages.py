"""Print the workspace packages with macOS-only code, whose tests ci.yml's
macOS job runs: those whose `src/` or `tests/` holds a Rust file that names
`target_os = "macos"` or `target_vendor = "apple"`.

The macOS job runs this with macOS's own Python 3.9."""
import json
from pathlib import Path
import re
import subprocess

MACOS_CODE = re.compile(r'target_os\s*=\s*"macos"|target_vendor\s*=\s*"apple"')
SOURCE_DIRECTORIES = ("src", "tests")


def has_macos_code(directory):
    return any(MACOS_CODE.search(path.read_text(errors="replace"))
               for source in SOURCE_DIRECTORIES
               for path in (directory / source).rglob("*.rs"))


def macos_packages(metadata):
    """The sorted names of *metadata*'s members with macOS-only code."""
    members = set(metadata["workspace_members"])
    return sorted(package["name"] for package in metadata["packages"]
                  if package["id"] in members
                  and has_macos_code(Path(package["manifest_path"]).parent))


def main():
    metadata = subprocess.run(["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
                              check=True, stdout=subprocess.PIPE, universal_newlines=True).stdout
    print(" ".join(macos_packages(json.loads(metadata))))


if __name__ == "__main__":
    main()
