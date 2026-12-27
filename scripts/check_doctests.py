"""Fail when a library whose manifest sets `doctest = false` holds a doc test,
which CI's doc test step would then pass over.

A library without doc tests sets it, so that step starts no rustdoc for it."""
import sys
from pathlib import Path

from affected_packages import cargo_metadata, holds_doctest

LIBRARY_KINDS = {"lib", "proc-macro"}


def skipped_doctests(metadata):
    """(package, path) for each file with a doc test in a workspace library
    that turns them off."""
    members = set(metadata["workspace_members"])
    return sorted((package["name"], str(path.relative_to(metadata["workspace_root"])))
                  for package in metadata["packages"] if package["id"] in members
                  for target in package["targets"]
                  if LIBRARY_KINDS & set(target["kind"]) and not target["doctest"]
                  for path in Path(target["src_path"]).parent.rglob("*.rs")
                  if holds_doctest(path.read_text()))


def main():
    found = skipped_doctests(cargo_metadata())
    for package, path in found:
        print(f"::error::{path} holds a doc test that never runs: remove `doctest = false` "
              f"from {package}'s Cargo.toml", file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
