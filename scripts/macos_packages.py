"""Print the workspace packages with macOS-only code, whose tests ci.yml's
macOS job runs: those whose `src/` or `tests/` holds a Rust file that names
`target_os = "macos"` or `target_vendor = "apple"`. Given package names, such
as the ones a PR affects, print only those among them; `all` or no names
prints every one."""
from pathlib import Path
import re
import sys

from affected_packages import cargo_metadata

MACOS_CODE = re.compile(r'target_os\s*=\s*"macos"|target_vendor\s*=\s*"apple"')
SOURCE_DIRECTORIES = ("src", "tests")


def has_macos_code(directory):
    return any(MACOS_CODE.search(path.read_text(errors="replace"))
               for source in SOURCE_DIRECTORIES
               for path in (directory / source).rglob("*.rs"))


def macos_packages(metadata, among=None):
    """The sorted names of *metadata*'s members with macOS-only code, limited
    to the names in *among* unless it is None."""
    members = set(metadata["workspace_members"])
    found = {package["name"] for package in metadata["packages"]
             if package["id"] in members and (among is None or package["name"] in among)
             and has_macos_code(Path(package["manifest_path"]).parent)}
    return sorted(found)


def main():
    names = sys.argv[1:]
    among = None if not names or names == ["all"] else set(names)
    print(" ".join(macos_packages(cargo_metadata(), among)))


if __name__ == "__main__":
    main()
