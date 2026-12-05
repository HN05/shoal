"""Fail when Rust code uses `libc` where `rustix` offers a safe wrapper:
every `libc::` path, whether a call, a type or a constant, that
`scripts/libc_uses.toml` does not list. AGENTS.md, under Code, states the
rule.

It reads every Rust file of the repository outside `target/` and hidden
directories, tests included, outside their comments and string literals. It
refuses a glob import of `libc` and another name for it, which would hide
what code names through them. An entry of the listing that matches nothing
fails."""
import re
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

from check_assert_messages import code

ALLOWED = Path(__file__).with_name("libc_uses.toml")
LISTING = f"scripts/{ALLOWED.name}"
RULE = ("make system calls through `rustix`, and use `libc` only for what `rustix` does not "
        f"offer, as `{LISTING}` lists with the reason; AGENTS.md, under Code, states the rule")

# A `libc::` path, with the item it names or the group of a `use`.
PATH = re.compile(r"(?<!\w)libc\s*::\s*(?:(?P<item>\w+)|\{(?P<group>[^}]*)\})")
# What a group names directly, before a `::`, ` as` or `,` of its own.
GROUP_ITEM = re.compile(r"(?:^|,)\s*(?P<item>\w+)")
# A glob import of `libc`, or another name for it, which would hide from the
# check each item code names through it.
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
    """The `libc` *item* that the file at *path* names at *line*."""
    path: str
    item: str
    line: int

    @property
    def key(self):
        return f"{self.path} {self.item}"


def line_at(stripped, offset):
    return stripped.count("\n", 0, offset) + 1


def file_uses(path, stripped):
    """Each `libc` item the code *stripped* of the file at *path* names."""
    found = []
    for match in PATH.finditer(stripped):
        items = ([match.group("item")] if match.group("item")
                 else GROUP_ITEM.findall(match.group("group")))
        found += [Use(path, item, line_at(stripped, match.start()))
                  for item in items if item != "self"]
    return found


def file_hiding(path, stripped):
    """A problem for each import in the code *stripped* of the file at
    *path* that hides the `libc` items it uses."""
    return [Problem(path, line_at(stripped, match.start()), HIDES)
            for match in HIDING.finditer(stripped)]


def rust_files(root):
    """{path relative to *root*: text} of each Rust file under *root*."""
    root = Path(root)
    return {path.relative_to(root).as_posix(): path.read_text()
            for path in sorted(root.rglob("*.rs"))
            if not any(SKIPPED.match(part) for part in path.relative_to(root).parts[:-1])}


def listed(listing):
    """{key: where it is listed} of each use the *listing* accepts, and the
    problems of its shape: a kept use without a reason, a pending list that
    is no list, or a use listed twice."""
    kept = listing.get("kept", {})
    pending = listing.get("pending", {})
    found = [Problem(LISTING, 0, f"`{key}` gives no reason: say what `rustix` lacks")
             for key, reason in sorted(kept.items()) if not reason.strip()]
    found += [Problem(LISTING, 0, f"`pending.{package}` is no list of uses")
              for package, keys in sorted(pending.items()) if not isinstance(keys, list)]
    entries = [(key, "kept") for key in kept] + [
        (key, f"pending.{package}") for package, keys in pending.items()
        if isinstance(keys, list) for key in keys]
    keys = [key for key, _ in entries]
    found += [Problem(LISTING, 0, f"`{key}` is listed twice: keep one entry")
              for key in sorted(set(keys)) if keys.count(key) > 1]
    return dict(entries), found


def problems(root, listing):
    """Every `libc` use under *root* that the *listing* does not accept,
    every import that hides such uses, and every stale or malformed entry of
    the *listing*, sorted."""
    entries, found = listed(listing)
    sources = {path: code(text) for path, text in rust_files(root).items()}
    uses = [use for path, stripped in sources.items() for use in file_uses(path, stripped)]
    found += [problem for path, stripped in sources.items()
              for problem in file_hiding(path, stripped)]
    found += [Problem(use.path, use.line, f"uses `libc::{use.item}`") for use in uses
              if use.key not in entries]
    keys = {use.key for use in uses}
    found += [Problem(LISTING, 0, f"`{key}` is listed under [{where}], but the file uses no "
                      "such item: remove its entry")
              for key, where in sorted(entries.items()) if key not in keys]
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
