"""Fail when production code reads the state of the machine in a place that
`scripts/host_readings.toml` does not list, with what a test daemon gets."""
import re
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

from affected_packages import Workspace, cargo_metadata
from production_sources import production_texts
from rust_source import code, rust_literals

ALLOWED = Path(__file__).with_name("host_readings.toml")
LISTING = f"scripts/{ALLOWED.name}"
RULE = ("a test daemon reads nothing of the machine that runs it: take the reading through "
        "`HostReadings`, which says what a fixed host answers, and list it in "
        f"`{LISTING}`; docs/design/daemon.md, under Host readings, says why")
TABLES = ("readings", "other")

# A process's own records, `/proc/self` and `/proc/{pid}`, say nothing of the
# machine's state. A bare `/proc` or `/sys` may be joined with any path below it.
PATHS = re.compile(r"/proc/(?!self\b)\w[^\s\"]*|/sys/[^\s\"]+|^/(?:proc|sys)(?=/?$)"
                   r"|/private/var/vm\b"
                   r"|\b(?:docker|podman)\.sock\b")
INTERFACES = {
    "IOKit": r"\bIO(?:PS|PM|Service|Register)\w+",
    "available_parallelism": r"\bavailable_parallelism\b",
    "getloadavg": r"\bgetloadavg\b",
    "host_statistics": r"\bhost_statistics\w*",
    "statfs": r"\bf?statfs\b",
    "statvfs": r"\bf?statvfs\b",
    "sysctl": r"\bsysctl(?:byname)?\s*\(|\bsysctl\s*::\s*read\b",
    "sysinfo": r"\bsysinfo\b",
    "zbus": r"\bzbus\s*::",
}


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int
    reason: str

    def __str__(self):
        return f"{self.path}:{self.line}: {self.reason}"


@dataclass(frozen=True)
class Reading:
    path: str
    subject: str
    line: int

    @property
    def key(self):
        return f"{self.path} {self.subject}"


def file_readings(path, text):
    found = [(match.group(0), offsets[match.start()])
             for literal, offsets in rust_literals(text)
             for match in PATHS.finditer(literal)]
    stripped = code(text)
    found += [(subject, match.start()) for subject, pattern in INTERFACES.items()
              for match in re.finditer(pattern, stripped)]
    return [Reading(path, subject, text.count("\n", 0, at) + 1) for subject, at in found]


def listed(listing):
    """The keys the *listing* holds, and the problems of its shape."""
    found = [Problem(LISTING, 0, f"[{table}] is no table of the listing: use "
                     + " or ".join(f"[{name}]" for name in TABLES))
             for table in sorted(set(listing) - set(TABLES))]
    entries = [(key, says) for table in TABLES for key, says in listing.get(table, {}).items()]
    found += [Problem(LISTING, 0, f"`{key}` says nothing: say what a test daemon gets, or why "
                      "it may read the machine")
              for key, says in sorted(entries) if not says.strip()]
    return {key for key, _ in entries}, found


def problems(root, directories, listing):
    keys, found = listed(listing)
    readings = [reading for path, text in production_texts(root, directories).items()
                for reading in file_readings(path, text)]
    found += [Problem(reading.path, reading.line, f"reads the machine through `{reading.subject}`")
              for reading in readings if reading.key not in keys]
    used = {reading.key for reading in readings}
    found += [Problem(LISTING, 0, f"`{key}` is listed, but the file reads no such thing: "
                      "remove its entry")
              for key in sorted(keys - used)]
    return sorted(set(found))


def main():
    metadata = cargo_metadata()
    directories = [directory for owned in Workspace.from_metadata(metadata).directories.values()
                   for directory in owned]
    found = problems(metadata["workspace_root"], directories, tomllib.loads(ALLOWED.read_text()))
    for problem in found:
        print(f"::error file={problem.path},line={problem.line}::{problem}; {RULE}",
              file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
