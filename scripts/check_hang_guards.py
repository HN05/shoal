"""Fail when test code limits a wait on real time with a plain time limit,
which counts the time a stalled machine holds every process, unless the
function pauses Tokio's clock or `scripts/hang_guards.toml` lists it."""
import re
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

from affected_packages import Workspace, cargo_metadata
from production_sources import test_texts
from rust_source import code

ALLOWED = Path(__file__).with_name("hang_guards.toml")
LISTING = f"scripts/{ALLOWED.name}"
RULE = ("guard a wait with `shoal_core::test_support::stalls::guard`, which leaves out the "
        "time the machine stalls and names the wait when it hangs; a test of a time limit "
        f"pauses Tokio's clock, and `{LISTING}` lists the other exceptions with the reason; "
        "docs/ci.md states the rule")

# Each shape names what it limits by a plain clock.
SHAPES = (
    (re.compile(r"(?<![\w.])(?:\w+\s*::\s*)*timeout(?:_at)?\s*\("), "`timeout`"),
    (re.compile(r"\.\s*recv_timeout\s*\("), "`recv_timeout`"),
    (re.compile(r"Instant\s*::\s*now\s*\(\s*\)\s*[<>]"
                r"|[<>]=?\s*(?:\w+\s*::\s*)*Instant\s*::\s*now\s*\(\s*\)"), "an `Instant` deadline"),
    (re.compile(r"\.\s*elapsed\s*\(\s*\)\s*<"), "an upper bound on `elapsed()`"),
    (re.compile(r"\bif\s[^{;]*\.\s*elapsed\s*\(\s*\)\s*>"), "a check that `elapsed()` passed a limit"),
    (re.compile(r"\.\s*wait_timeout(?:_while|_ms)?\s*\("), "`wait_timeout`"),
    (re.compile(r"(?<![=!<>])=\s*(?:\w+\s*::\s*)*sleep(?:_until)?\s*\("), "a `sleep` it races"),
)
FUNCTION = re.compile(r"\bfn\s+(?P<name>\w+)")
PAUSED_TEST = re.compile(r"#\[\s*[\w:]*test\s*\([^\]]*\bstart_paused\s*=\s*true[^\]]*\)\s*\]"
                         r"(?:\s*#\[[^\]]*\])*\s*(?:pub(?:\([\w:\s]+\))?\s+)?(?:async\s+)?"
                         r"fn\s+(?P<name>\w+)")
CLOCK = re.compile(r"\btime\s*::\s*(?P<call>pause|resume)\s*\(\s*\)")
# A wait that a `HangGuard` bounds already leaves stalls out.
GUARDED = re.compile(r"\s*\(\s*[^,;]*\.\s*remaining\s*\(\s*\)")
DEFINES = re.compile(r"\bfn\s+$")


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int
    reason: str

    def __str__(self):
        return f"{self.path}:{self.line}: {self.reason}"


@dataclass(frozen=True)
class Limit:
    path: str
    function: str
    line: int
    shape: str

    @property
    def key(self):
        return f"{self.path} {self.function}"


def functions(text):
    """(start, name, paused) of each function in *text*, in order, where
    *paused* says whether the test starts with Tokio's clock paused."""
    paused = {match.group("name") for match in PAUSED_TEST.finditer(text)}
    return [(start.start(), start.group("name"), start.group("name") in paused)
            for start in FUNCTION.finditer(text)]


def on_paused_clock(text, owner, at):
    """Whether the limit at *at* runs on a paused clock, which only advances
    when every task waits: its test starts paused, or pauses before it, and
    has not resumed the clock since."""
    calls = [call.group("call") for call in CLOCK.finditer(text, owner[0], at)]
    return calls[-1] == "pause" if calls else owner[2]


def file_limits(path, text):
    text = code(text)
    owners = functions(text)
    found = []
    for pattern, shape in SHAPES:
        for match in pattern.finditer(text):
            if DEFINES.search(text, max(0, match.start() - 8), match.start()):
                continue
            if GUARDED.match(text, match.end() - 1):
                continue
            owner = next((owner for owner in reversed(owners) if owner[0] < match.start()), None)
            if owner is not None and on_paused_clock(text, owner, match.start()):
                continue
            found.append(Limit(path, owner[1] if owner else "", text.count("\n", 0, match.start())
                               + 1, shape))
    return found


def listed(listing):
    kept = listing.get("kept", {})
    found = [Problem(LISTING, 0, f"[{table}] is no table of the listing: list each function "
                     "under [kept] with the reason its limit counts real time")
             for table in sorted(set(listing) - {"kept"})]
    found += [Problem(LISTING, 0, f"`{key}` gives no reason: say why its limit counts real time")
              for key, reason in sorted(kept.items()) if not reason.strip()]
    return set(kept), found


def problems(root, directories, listing):
    kept, found = listed(listing)
    limits = [limit for path, text in test_texts(root, directories).items()
              for limit in file_limits(path, text)]
    found += [Problem(limit.path, limit.line, f"`{limit.function}` limits a wait with "
                      f"{limit.shape}") for limit in limits if limit.key not in kept]
    keys = {limit.key for limit in limits}
    found += [Problem(LISTING, 0, f"`{key}` is listed under [kept], but the function limits no "
                      "wait by a plain clock: remove its entry")
              for key in sorted(kept) if key not in keys]
    return sorted(set(found))


def main():
    metadata = cargo_metadata()
    directories = [directory for owned in Workspace.from_metadata(metadata).directories.values()
                   for directory in owned]
    found = problems(metadata["workspace_root"], directories,
                     tomllib.loads(ALLOWED.read_text()))
    for problem in found:
        print(f"::error file={problem.path},line={problem.line}::{problem}; {RULE}",
              file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
