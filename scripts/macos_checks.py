"""Print the steps ci.yml's macOS job runs for the commits since a base, one
per line:

- `check`: `cargo check --all-targets`, which compiles the code only macOS
  builds, when the commits can affect a package with such code and no `build`
  covers it.
- `build`: the build of every test, binary the tests run and example, which
  links against Apple's frameworks, when the commits change the dependencies,
  Cargo's configuration or macOS code, or a test step follows. The test steps
  run what it built.
- `test <filterset>`: the tests of the packages whose macOS code they change.
- `python <filterset>`: the tests that run the Python package Shoal ships,
  when the commits change its sources or what generates it.

Without a base, or one Git shares no history with, it prints every step, with
the tests of every package with macOS code. macOS code is a Rust file that
names `target_os = "macos"` or `target_vendor = "apple"`, or a module declared
under such a `cfg`, and the modules within it.

The macOS job runs this with macOS's own Python 3.9."""
from pathlib import Path, PurePosixPath
import re
import subprocess
import sys

from affected_packages import ALL, Workspace, cargo_metadata, changed_paths, under

MACOS = r'target_os\s*=\s*"macos"|target_vendor\s*=\s*"apple"'
MACOS_CODE = re.compile(MACOS)
# A `cfg` attribute, then any other attributes and a visibility, before a module.
DECLARATION = r'#\[cfg\(([^\]]*)\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+{}\s*;'
# Changes that can make the link need another framework or symbol.
LINK_INPUTS = ("Cargo.lock", ".cargo/")
# The sources of the Python package and what generates it: shoal-cli's
# commands with their output pins, and the OpenRPC document with its renderer.
PYTHON_INPUTS = ("crates/shoal-cli/", "crates/shoal-bindings/", "crates/shoal-core/build.rs",
                 "crates/shoal-core/src/python.rs", "crates/shoal-core/src/python/")
# The tests that install the package and run its Python tests.
PYTHON_TESTS = ("python package(=shoal-cli) & test(/^cli::python_package::tests::/)"
                " | package(=shoal-bindings) & test(=python::tests::the_bindings_read_and_write_their_types)")
SOURCE_DIRECTORIES = ("src", "tests")


def declaration(path, read):
    """The file that declares the module *path* holds, and the module's name,
    or None for a crate or test root."""
    path = PurePosixPath(path)
    if path.name in ("lib.rs", "main.rs") or path.parent.name == "tests":
        return None
    if path.name == "mod.rs":
        name, container = path.parent.name, path.parent.parent
    else:
        name, container = path.stem, path.parent
    for candidate in (container / "mod.rs", container.with_suffix(".rs"),
                      container / "lib.rs", container / "main.rs"):
        if read(str(candidate)) is not None:
            return str(candidate), name
    return None


def macos_only(path, read):
    """Whether macOS alone builds the module *path* holds: its declaration, or
    that of a module around it, sits under a macOS `cfg`."""
    declared = declaration(path, read)
    if declared is None:
        return False
    parent, name = declared
    pattern = re.compile(DECLARATION.format(re.escape(name)))
    if any(MACOS_CODE.search(cfg) and "not(" not in cfg for cfg in pattern.findall(read(parent))):
        return True
    return macos_only(parent, read)


def touches_macos(path, read):
    text = read(path)
    return path.endswith(".rs") and text is not None and (
        MACOS_CODE.search(text) is not None or macos_only(path, read))


def macos_packages(metadata):
    """A module declared under a macOS `cfg` sits in the package that declares
    it."""
    members = set(metadata["workspace_members"])
    return sorted(package["name"] for package in metadata["packages"]
                  if package["id"] in members
                  and any(MACOS_CODE.search(path.read_text(errors="replace"))
                          for source in SOURCE_DIRECTORIES
                          for path in (Path(package["manifest_path"]).parent / source).rglob("*.rs")))


def filterset(packages):
    return " | ".join(f"package(={package})" for package in packages)


def steps(workspace, macos, paths, touches):
    """The steps for changes to *paths*, or for everything when *paths* is
    None."""
    if paths is None:
        return ["build", f"test {filterset(macos)}", PYTHON_TESTS]
    python = [PYTHON_TESTS] if any(under(path, prefix) for path in paths
                                   for prefix in PYTHON_INPUTS) else []
    affected = workspace.affected(paths)
    if affected != ALL and not set(affected) & set(macos):
        return ["build"] + python if python else []
    changed = sorted({workspace.owner(path) for path in paths if touches(path)} & set(macos))
    link = changed or any(under(path, prefix) or PurePosixPath(path).name == "Cargo.toml"
                          for path in paths for prefix in LINK_INPUTS)
    tests = ([f"test {filterset(changed)}"] if changed else []) + python
    # Never both: cargo reuses nothing of a check in a build.
    return ["build"] + tests if link or tests else ["check"]


def reader(base):
    """Read a path as the checkout holds it, or as *base* did once it is gone."""
    def read(path):
        if Path(path).is_file():
            return Path(path).read_text(errors="replace")
        shown = subprocess.run(["git", "show", f"{base}:{path}"], stdout=subprocess.PIPE,
                               stderr=subprocess.DEVNULL, universal_newlines=True)
        return shown.stdout if shown.returncode == 0 else None
    return read


def main():
    base = sys.argv[1] if len(sys.argv) > 1 else ""
    metadata = cargo_metadata()
    paths = changed_paths(base) if base else None
    read = reader(base)
    for step in steps(Workspace.from_metadata(metadata), macos_packages(metadata), paths,
                      lambda path: touches_macos(path, read)):
        print(step)


if __name__ == "__main__":
    main()
