"""Print the workspace packages a branch's commits can affect: those whose
directory they change and every package that depends on one of them.

It prints `all` when every package is affected or Git finds no merge base
with the base commit, else each affected package's name on a line of its
own. With `--nextest-filter`, it prints the nextest filterset of the tests
to run instead, or `all`. With `--doctests`, it prints only the affected
packages whose sources hold a doc test, or `all`."""
import argparse
import json
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path, PurePosixPath

ALL = "all"
# Paths every package's build, or CI's choice of what to build, reads; one
# ending in `/` is a directory.
WORKSPACE_INPUTS = (
    "Cargo.toml",
    "Cargo.lock",
    ".cargo/",
    ".config/",
    "clippy.toml",
    ".shoal.toml",
    ".shoal/",
    ".forgejo/workflows/ci.yml",
    ".forgejo/scripts/check-toolchain.sh",
    ".forgejo/scripts/fetch-base.sh",
    ".forgejo/scripts/lock-target-dir.sh",
    ".forgejo/scripts/rustc-checksums.sh",
    "scripts/affected_packages.py",
    "scripts/check_package_sources.py",
    "scripts/ci_rust.py",
    "scripts/integration_tests.toml",
)
# The root package's directory is the workspace's, so it owns only these.
ROOT_PACKAGE_DIRECTORIES = ("src/", "tests/")
INTEGRATION_BINARY = "integration"
INTEGRATION_DIRECTORY = "tests/integration/"
INTEGRATION_TESTS = "scripts/integration_tests.toml"
SHARED_MODULES = ("main", "support")
# A doc comment's code fence, with the info string an opening fence carries.
DOC_FENCE = re.compile(r"^\s*//[/!]\s*(?:```|~~~)(.*)$")
# The words of an info string that keep a code block Rust. rustdoc tests a
# block whose words are all such, or include `rust`, unless one is `ignore`.
RUST_BLOCK_WORDS = re.compile(r"rust|compile_fail|no_run|should_panic|test_harness|standalone_crate"
                              r"|ignore-\S+|edition\d+|E\d{4}")


def under(path, prefix):
    return path.startswith(prefix) if prefix.endswith("/") else path == prefix


@dataclass(frozen=True)
class Workspace:
    # Each package's directories, relative to the workspace root and ending
    # in `/`.
    directories: dict
    # Each package's dependents in the workspace, through normal, build and
    # dev dependencies alike.
    dependents: dict

    @classmethod
    def from_metadata(cls, metadata):
        root = PurePosixPath(metadata["workspace_root"])
        members = set(metadata["workspace_members"])
        packages = [package for package in metadata["packages"] if package["id"] in members]
        names = {package["name"] for package in packages}
        directories = {}
        dependents = {name: set() for name in names}
        for package in packages:
            directory = PurePosixPath(package["manifest_path"]).parent.relative_to(root)
            directories[package["name"]] = (
                ROOT_PACKAGE_DIRECTORIES if directory == PurePosixPath(".")
                else (f"{directory}/",))
            for dependency in package["dependencies"]:
                if dependency.get("path") and dependency["name"] in names:
                    dependents[dependency["name"]].add(package["name"])
        return cls(directories, dependents)

    @property
    def root(self):
        return next(name for name, owned in self.directories.items()
                    if owned == ROOT_PACKAGE_DIRECTORIES)

    def owner(self, path):
        return next((name for name, owned in self.directories.items()
                     if any(path.startswith(directory) for directory in owned)), None)

    def affected(self, paths):
        selected = set()
        for path in paths:
            if any(under(path, prefix) for prefix in WORKSPACE_INPUTS):
                return ALL
            owner = self.owner(path)
            if owner is not None:
                selected.add(owner)
        pending = list(selected)
        while pending:
            for dependent in self.dependents[pending.pop()] - selected:
                selected.add(dependent)
                pending.append(dependent)
        return ALL if selected == set(self.directories) else sorted(selected)

    def integration_modules(self, paths, modules_by_crate):
        """None when every module of the integration binary must run for changes
        to *paths*, else the sorted modules *modules_by_crate* names for each
        changed crate, with the top-level module of each changed integration test
        file."""
        modules = set()
        for path in paths:
            if any(under(path, prefix) for prefix in WORKSPACE_INPUTS):
                return None
            owner = self.owner(path)
            if owner is None:
                continue
            if owner == self.root:
                module = integration_module(path)
                if module is None:
                    return None
                modules.add(module)
            elif owner in modules_by_crate:
                modules.update(modules_by_crate[owner])
            else:
                reached = self.affected([path])
                if reached == ALL or self.root in reached:
                    return None
        return sorted(modules)

    def nextest_filter(self, paths, modules_by_crate):
        """`ALL`, or the nextest filterset of the tests changes to *paths* can
        affect, empty when they affect no package."""
        affected = self.affected(paths)
        modules = self.integration_modules(paths, modules_by_crate)
        if affected == ALL and modules is None:
            return ALL
        packages = set(self.directories) if affected == ALL else set(affected)
        sets = [f"package(={name})" for name in sorted(packages - {self.root})]
        if self.root in packages:
            sets.append(root_filter(self.root, modules))
        return " | ".join(sets)


def integration_module(path):
    """The top-level module of the integration test binary that *path* belongs
    to, or None for any other file and for the modules every module shares."""
    if not path.startswith(INTEGRATION_DIRECTORY):
        return None
    top = PurePosixPath(path[len(INTEGRATION_DIRECTORY):]).parts[0].removesuffix(".rs")
    return None if top in SHARED_MODULES else top


def holds_doctest(source):
    """Whether *source*, a Rust file, holds a fenced code block in a line doc
    comment that rustdoc tests. Indented blocks and `/** */` comments, which
    the workspace does not use, go unseen."""
    opening = True
    for line in source.splitlines():
        fence = DOC_FENCE.match(line)
        if fence is None:
            continue
        if opening:
            words = [word for word in re.split(r"[\s,]+", fence.group(1)) if word]
            rust = "rust" in words or all(RUST_BLOCK_WORDS.fullmatch(word) for word in words)
            if rust and "ignore" not in words:
                return True
        opening = not opening
    return False


def doctested(workspace, packages, root):
    """The packages among *packages* whose Rust files under *root* hold a
    doc test."""
    return [name for name in packages
            if any(holds_doctest(path.read_text())
                   for directory in workspace.directories[name]
                   for path in (root / directory).rglob("*.rs"))]


def root_filter(root, modules):
    if modules is None:
        return f"package(={root})"
    selected = f" | test(/^({'|'.join(modules)})::/)" if modules else ""
    return f"(package(={root}) & (!binary(={INTEGRATION_BINARY}){selected}))"


def modules_by_crate(root=Path(__file__).resolve().parent.parent):
    # Imported here: ci.yml's macOS job runs the rest of this module with
    # macOS's own Python 3.9, which lacks tomllib.
    import tomllib
    listed = tomllib.loads((root / INTEGRATION_TESTS).read_text())["crates"]
    for crate, modules in listed.items():
        for module in modules:
            file = root / INTEGRATION_DIRECTORY / (module.replace("::", "/") + ".rs")
            if not file.is_file():
                raise SystemExit(f"{INTEGRATION_TESTS}: {crate} names {module}, which {file} does not hold")
    return listed


def cargo_metadata():
    metadata = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        check=True, stdout=subprocess.PIPE, text=True).stdout
    return json.loads(metadata)


def changed_paths(base, cwd=None, env=None):
    """The paths the commits since HEAD's merge base with *base* change, both
    names of a renamed file among them, or None when Git has no such merge
    base, as when *base* is missing from a shallow clone."""
    merge_base = subprocess.run(["git", "merge-base", base, "HEAD"],
                                cwd=cwd, env=env, capture_output=True, text=True)
    if merge_base.returncode != 0:
        return None
    diff = subprocess.run(
        ["git", "diff", "--name-only", "--no-renames", "-z", merge_base.stdout.strip(), "HEAD"],
        cwd=cwd, env=env, check=True, capture_output=True, text=True).stdout
    return [path for path in diff.split("\0") if path]


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("base", help="the commit the branch is compared with, such as origin/main")
    parser.add_argument("--nextest-filter", action="store_true",
                        help="print the nextest filterset of the tests to run instead")
    parser.add_argument("--doctests", action="store_true",
                        help="print only the affected packages that hold a doc test")
    arguments = parser.parse_args()
    paths = changed_paths(arguments.base)
    if paths is None:
        print(f"no merge base with {arguments.base}: every package is affected", file=sys.stderr)
        print(ALL)
        return
    metadata = cargo_metadata()
    workspace = Workspace.from_metadata(metadata)
    if arguments.nextest_filter:
        print(workspace.nextest_filter(paths, modules_by_crate()))
        return
    affected = workspace.affected(paths)
    if arguments.doctests and affected != ALL:
        affected = doctested(workspace, affected, Path(metadata["workspace_root"]))
    for name in [ALL] if affected == ALL else affected:
        print(name)


if __name__ == "__main__":
    main()
