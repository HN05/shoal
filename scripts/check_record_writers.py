"""Fail when a crate makes the writer of a core record kind that another
crate owns, or when `scripts/record_writers.toml` does not name the owner
of each such writer once."""
import re
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

from affected_packages import Workspace, cargo_metadata
from production_sources import RUST_COMMENT, sources
from rust_source import blank

WRITERS = Path(__file__).with_name("record_writers.toml")
LISTING = f"scripts/{WRITERS.name}"
PUBLIC_WRITER = re.compile(r"\bwriter\s*=\s*pub\s+(\w+)\s*;")
SEEDS = "crates/shoal-store/src/test_support/"
RULE = ("only the crate that owns a record kind writes its records, and other crates' "
        "tests record them through shoal-store's seeds; docs/design/daemon.md, under "
        "Record kinds, says why")


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int
    writer: str
    reason: str

    def __str__(self):
        return f"{self.path}:{self.line}: `{self.writer}` {self.reason}"


def made_writers(workspace, path, code, writers):
    """Each writer of *writers*, {writer: owner}, that the Rust file at *path*
    makes outside its owner and the seeds."""
    crate = workspace.owner(path)
    for writer, owner in sorted(writers.items()):
        if crate == owner or path.startswith(SEEDS):
            continue
        for made in re.finditer(rf"\b{writer}::new\s*\(", code):
            yield Problem(path, code.count("\n", 0, made.start()) + 1, writer,
                          f"is made in {crate}, but {owner} owns its kind: change the records "
                          f"through an operation of {owner}, or in a test through "
                          "shoal-store's seeds")


def problems(root, directories, writers):
    """Each writer that a crate other than its owner makes, each public writer
    *writers* does not name, and each it names that no kind declares."""
    workspace = Workspace(directories, build_dependents={}, dev_dependents={})
    every = [directory for owned in directories.values() for directory in owned]
    found, declared = [], set()
    for path in sources(root, every):
        text = (Path(root) / path).read_text()
        code = RUST_COMMENT.sub(lambda match: blank(match.group(0)), text)
        for public in PUBLIC_WRITER.finditer(code):
            declared.add(public.group(1))
            if public.group(1) not in writers:
                found.append(Problem(path, code.count("\n", 0, public.start()) + 1,
                                     public.group(1), "can be made by any crate: name the "
                                     f"crate that owns its kind under [writers] in {LISTING}"))
        found += made_writers(workspace, path, code, writers)
    found += [Problem(LISTING, 0, writer, "is listed under [writers], but no kind declares it "
                      "with `writer = pub`: remove its entry")
              for writer in sorted(writers) if writer not in declared]
    found += [Problem(LISTING, 0, writer, f"is owned by {owner}, which is no crate of the "
                      "workspace: name the crate that owns its kind")
              for writer, owner in sorted(writers.items()) if owner not in directories]
    return sorted(found)


def main():
    metadata = cargo_metadata()
    directories = Workspace.from_metadata(metadata).directories
    writers = tomllib.loads(WRITERS.read_text())["writers"]
    found = problems(metadata["workspace_root"], directories, writers)
    for problem in found:
        print(f"::error file={problem.path},line={problem.line}::{problem}; {RULE}",
              file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
