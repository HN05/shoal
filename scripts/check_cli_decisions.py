"""Fail when the CLI's production code names what decides a command in the
daemon's place: config resolution, the store, or `shoal-git`. AGENTS.md,
under Crates, states the rule.

It reads `shoal-cli`'s Rust sources outside their comments, string literals
and test code. A file `scripts/cli_decisions.toml` lists is exempt, and an
entry whose file names none of these fails, so no entry outlives its reads."""
import re
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

from affected_packages import Workspace, cargo_metadata
from check_assert_messages import code
from check_table_owners import production_texts

PACKAGE = "shoal-cli"
ALLOWED = Path(__file__).with_name("cli_decisions.toml")
LISTING = f"scripts/{ALLOWED.name}"
RULE = ("the CLI decides nothing a daemon request can decide; AGENTS.md, under Crates, "
        "says what it keeps")

# What each kind of read names, in code without comments or strings; the group
# that matches marks the name. Resolving a `ConfigTarget` goes through
# `shoal_workers::settings` or the layers `config_layers` fetches.
READS = {
    "config resolution": re.compile(
        r"\b(Effective|ConfigLayers|config_layers|Config\s*::\s*load\w*|resolve\s*::\s*Stack"
        r"|config\s*::\s*configuration|config\s*::\s*check\s*::\s*(?:check|files_at)"
        r"|settings\s*::\s*(?:of|configuration|configured_environment))\b"),
    "the store": re.compile(r"\b(shoal_store|rusqlite)\b"),
    "`shoal-git`": re.compile(
        r"\b(git|shoal_git)\s*::|\buse\b[^;]*?\b(git|shoal_git)\b"
    ),
}


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int
    reason: str

    def __str__(self):
        return f"{self.path}:{self.line}: {self.reason}"


def file_reads(text):
    """(line, kind) of the first read of each kind the Rust *text* names."""
    text = code(text)
    found = []
    for kind, pattern in READS.items():
        if match := pattern.search(text):
            at = next(start for start in map(match.start, range(1, pattern.groups + 1))
                      if start >= 0)
            found.append((text.count("\n", 0, at) + 1, kind))
    return found


def listed(listing):
    """The paths the *listing* exempts, and the problems of its shape: a
    path listed twice, a file of the process without a reason, or files
    moved under a key that is no issue's number."""
    process = listing.get("process", {})
    moves = listing.get("moves", {})
    paths = list(process) + [path for moved in moves.values() for path in moved]
    found = [Problem(LISTING, 0, f"`{path}` is listed twice: keep one entry")
             for path in sorted(set(paths)) if paths.count(path) > 1]
    found += [Problem(LISTING, 0, f"`{path}` gives no reason: say what only the CLI's "
                      "process or terminal holds that it reads")
              for path, reason in sorted(process.items()) if not reason.strip()]
    found += [Problem(LISTING, 0, f"`moves.{issue}` names no issue: list the files under "
                      "the number of the issue that moves them")
              for issue in sorted(moves) if not issue.isdigit()]
    return set(paths), found


def problems(root, directories, listing):
    """Every refused read and stale or malformed entry of the *listing* in
    the package whose *directories* lie under *root*, sorted."""
    entries, found = listed(listing)
    reading = {path: reads for path, text in production_texts(root, directories).items()
               if path.endswith(".rs") and (reads := file_reads(text))}
    found += [Problem(path, line, f"names {kind}: ask the daemon instead")
              for path, reads in sorted(reading.items()) if path not in entries
              for line, kind in reads]
    found += [Problem(LISTING, 0, f"`{path}` is listed, but names none of config resolution, "
                      "the store or `shoal-git`: remove its entry")
              for path in sorted(entries) if path not in reading]
    return sorted(found)


def main():
    metadata = cargo_metadata()
    directories = Workspace.from_metadata(metadata).directories[PACKAGE]
    found = problems(metadata["workspace_root"], directories,
                     tomllib.loads(ALLOWED.read_text()))
    for problem in found:
        print(f"::error file={problem.path},line={problem.line}::{problem}; {RULE}",
              file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
