"""Fail when production code keeps process-global state: a static that holds
what can change, a read of the environment outside the modules that build a
process's context at startup, or a change to the process's environment."""
import re
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

from affected_packages import Workspace, cargo_metadata
from rust_source import blank, code
from production_sources import TEST_ONLY, block_end, production_texts

ALLOWED = Path(__file__).with_name("process_globals.toml")
LISTING = f"scripts/{ALLOWED.name}"
RULE = ("a process reads its environment once at startup and passes it down, and a static "
        "holds only a cache whose answer cannot change for its key or a value set once at "
        "startup; AGENTS.md, under Code, states the rule")

READS_ENVIRONMENT = "env::var"
CHANGES_ENVIRONMENT = "env::set_var"

# `'static` is a lifetime.
STATIC = re.compile(r"(?<!')\bstatic\s+(?P<mut>mut\s+)?(?:ref\s+)?(?P<name>\w+)\s*:(?P<type>[^=;]*)")
CHANGES = re.compile(r"\b(Mutex|RwLock|Notify|Sender|Atomic\w*|OnceLock|OnceCell|LazyLock"
                     r"|LazyCell|Lazy|Cell|RefCell|Semaphore|CommitAnswers)\b")
LOCALS = re.compile(r"\b(?P<kind>thread_local|task_local)\s*!\s*\{")
LOCAL_NAME = re.compile(r"\bstatic\s+(?P<name>\w+)")
ENVIRONMENT = {"var": READS_ENVIRONMENT, "var_os": READS_ENVIRONMENT,
               "vars": READS_ENVIRONMENT, "vars_os": READS_ENVIRONMENT,
               "set_var": CHANGES_ENVIRONMENT, "remove_var": CHANGES_ENVIRONMENT}
ENVIRONMENT_CALL = re.compile(r"\benv\s*::\s*(?P<function>" + "|".join(ENVIRONMENT) + r")\b")
ENVIRONMENT_IMPORT = re.compile(r"\buse\s+std\s*::\s*env\s*::\s*(?:\{(?P<group>[^}]*)\}|(?P<one>\w+))")
TEST_ITEM = re.compile(r"#\[cfg\(\s*(?:" + TEST_ONLY + r")\s*\)\]")


@dataclass(frozen=True, order=True)
class Problem:
    path: str
    line: int
    reason: str

    def __str__(self):
        return f"{self.path}:{self.line}: {self.reason}"


@dataclass(frozen=True)
class Found:
    path: str
    subject: str
    line: int
    reason: str

    @property
    def key(self):
        return f"{self.path} {self.subject}"


def without_test_items(text, stripped):
    at = 0
    while match := TEST_ITEM.search(text, at):
        at = match.end()
        if stripped[match.start()] != "#":
            continue
        end = item_end(stripped, match.end())
        stripped = stripped[:match.start()] + blank(stripped[match.start():end]) + stripped[end:]
        at = end
    return stripped


def item_end(stripped, at):
    """The offset past the item of the code *stripped* that starts at *at*:
    past its first `;` outside brackets, or past the block its first `{`
    opens and a `;` right after it; at the `}` that closes the block it is
    in."""
    depth = 0
    for token in re.finditer(r"[;{}()\[\]]", stripped[at:]):
        char, position = token.group(0), at + token.start()
        if char in "([":
            depth += 1
        elif char in ")]":
            depth -= 1
        elif char == ";" and depth == 0:
            return position + 1
        elif char == "{" and depth == 0:
            end = block_end(stripped, position + 1)
            follow = re.match(r"\s*;", stripped[end:])
            return end + (follow.end() if follow else 0)
        elif char == "}" and depth == 0:
            return position
    return len(stripped)


def file_found(path, text):
    stripped = without_test_items(text, code(text))
    kept = [*local_statics(stripped), *changing_statics(stripped), *environment_uses(stripped)]
    return [Found(path, subject, stripped.count("\n", 0, at) + 1, reason)
            for subject, at, reason in kept]


def local_blocks(stripped):
    return [(local, block_end(stripped, local.end())) for local in LOCALS.finditer(stripped)]


def local_statics(stripped):
    for local, end in local_blocks(stripped):
        kind = local.group("kind").replace("_", "-")
        for name in LOCAL_NAME.finditer(stripped, local.end(), end):
            yield name.group("name"), name.start(), f"`{name.group('name')}` is a {kind}"


def changing_statics(stripped):
    locals = [range(local.start(), end) for local, end in local_blocks(stripped)]
    for match in STATIC.finditer(stripped):
        changes = CHANGES.search(match.group("type"))
        if any(match.start() in local for local in locals) or not (changes or match.group("mut")):
            continue
        name = match.group("name")
        reason = (f"`{name}` is a `static mut`" if match.group("mut")
                  else f"static `{name}` holds `{changes.group(1)}`")
        yield name, match.start(), reason


def environment_uses(stripped):
    for call in ENVIRONMENT_CALL.finditer(stripped):
        yield environment_use(call.group("function"), call.start())
    for use in ENVIRONMENT_IMPORT.finditer(stripped):
        for name in re.findall(r"\w+", use.group("group") or use.group("one")):
            if name in ENVIRONMENT:
                yield environment_use(name, use.start())


def environment_use(function, at):
    subject = ENVIRONMENT[function]
    if subject == READS_ENVIRONMENT:
        reason = (f"reads the environment with `env::{function}` outside the startup modules: "
                  "take the value from the process's context")
    else:
        reason = (f"changes the environment with `env::{function}`: build a child's "
                  "environment on its `Command`")
    return subject, at, reason


def listed(listing):
    """{key: where it is listed} of each entry the *listing* accepts, and
    the problems of its shape: an entry listed twice, one without a reason,
    a static entry that names the environment, or offenders under a key
    that is no issue's number."""
    startup = listing.get("startup", {})
    statics = listing.get("statics", {})
    removes = listing.get("removes", {})
    found = [Problem(LISTING, 0, f"`{path}` gives no reason: say what context it builds")
             for path, reason in sorted(startup.items()) if not reason.strip()]
    found += [Problem(LISTING, 0, f"`{key}` gives no reason: say why its answer cannot change "
                      "for its key, or that it is set once at startup")
              for key, reason in sorted(statics.items()) if not reason.strip()]
    found += [Problem(LISTING, 0, f"`{key}` names no static: list a module that reads the "
                      "environment under [startup]")
              for key in sorted(statics) if key.split(" ")[-1].startswith("env::")]
    found += [Problem(LISTING, 0, f"`removes.{issue}` names no issue: list the offenders under "
                      "the number of the issue that removes them")
              for issue in sorted(removes) if not issue.isdigit()]
    entries = ([(f"{path} {READS_ENVIRONMENT}", "startup") for path in startup]
               + [(key, "statics") for key in statics]
               + [(key, f"removes.{issue}") for issue, keys in removes.items() for key in keys])
    keys = [key for key, _ in entries]
    found += [Problem(LISTING, 0, f"`{key}` is listed twice: keep one entry")
              for key in sorted(set(keys)) if keys.count(key) > 1]
    return dict(entries), found


def problems(root, directories, listing):
    entries, found = listed(listing)
    kept = [item for path, text in production_texts(root, directories).items()
            if path.endswith(".rs") for item in file_found(path, text)]
    found += [Problem(item.path, item.line, item.reason) for item in kept
              if item.key not in entries]
    keys = {item.key for item in kept}
    found += [Problem(LISTING, 0, f"`{key}` is listed under [{where}], but the file keeps no "
                      "such state: remove its entry")
              for key, where in sorted(entries.items()) if key not in keys]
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
