"""Fail when Rust code uses a `libc` item that `scripts/libc_uses.toml` does
not list."""
import re
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

from rust_source import code

ALLOWED = Path(__file__).with_name("libc_uses.toml")
LISTING = f"scripts/{ALLOWED.name}"
RULE = ("make system calls through `rustix`, and use `libc` only for what `rustix` does not "
        f"offer, as `{LISTING}` lists with the reason; AGENTS.md, under Code, states the rule")

PATH = re.compile(r"(?<!\w)libc\s*::\s*(?:(?P<item>\w+)|\{(?P<group>[^}]*)\})")
GROUP_ITEM = re.compile(r"(?:^|,)\s*(?P<item>\w+)")
# A glob import of `libc`, or another name for it, hides the items code
# names through it.
HIDING = re.compile(r"(?<!\w)libc\s*::\s*(?:\*|\{[^}]*(?:\*|\bself\s+as\b)[^}]*\})"
                    r"|(?<!\w)libc\s+as\s+\w+")
HIDES = ("imports `libc` as a glob or under another name, which hides the items it uses: "
         "name each as `libc::<item>`")
SKIPPED = re.compile(r"^(?:target|\..*)$")


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int
    reason: str

    def __str__(self):
        return f"{self.path}:{self.line}: {self.reason}"


@dataclass(frozen=True)
class Use:
    path: str
    item: str
    line: int

    @property
    def key(self):
        return f"{self.path} {self.item}"


def line_at(stripped, offset):
    return stripped.count("\n", 0, offset) + 1


def file_uses(path, stripped):
    found = []
    for match in PATH.finditer(stripped):
        items = ([match.group("item")] if match.group("item")
                 else GROUP_ITEM.findall(match.group("group")))
        found += [Use(path, item, line_at(stripped, match.start()))
                  for item in items if item != "self"]
    return found


def file_hiding(path, stripped):
    return [Problem(path, line_at(stripped, match.start()), HIDES)
            for match in HIDING.finditer(stripped)]


def rust_files(root):
    root = Path(root)
    return {path.relative_to(root).as_posix(): path.read_text()
            for path in sorted(root.rglob("*.rs"))
            if not any(SKIPPED.match(part) for part in path.relative_to(root).parts[:-1])}


def listed(listing):
    """The key of each use the *listing* keeps, and the problems of its
    shape: a table other than [kept], or a kept use without a reason."""
    kept = listing.get("kept", {})
    found = [Problem(LISTING, 0, f"[{table}] is no table of the listing: list each use "
                     "under [kept] with what `rustix` lacks")
             for table in sorted(set(listing) - {"kept"})]
    found += [Problem(LISTING, 0, f"`{key}` gives no reason: say what `rustix` lacks")
              for key, reason in sorted(kept.items()) if not reason.strip()]
    return set(kept), found


def problems(root, listing):
    kept, found = listed(listing)
    sources = {path: code(text) for path, text in rust_files(root).items()}
    uses = [use for path, stripped in sources.items() for use in file_uses(path, stripped)]
    found += [problem for path, stripped in sources.items()
              for problem in file_hiding(path, stripped)]
    found += [Problem(use.path, use.line, f"uses `libc::{use.item}`") for use in uses
              if use.key not in kept]
    keys = {use.key for use in uses}
    found += [Problem(LISTING, 0, f"`{key}` is listed under [kept], but the file uses no "
                      "such item: remove its entry")
              for key in sorted(kept) if key not in keys]
    return sorted(set(found))


def main():
    root = Path(__file__).resolve().parent.parent
    found = problems(root, tomllib.loads(ALLOWED.read_text()))
    for problem in found:
        print(f"::error file={problem.path},line={problem.line}::{problem}; {RULE}",
              file=sys.stderr)
    if found:
        sys.exit(1)


if __name__ == "__main__":
    main()
