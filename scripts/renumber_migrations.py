#!/usr/bin/env python3
"""Rebase the current branch onto the default branch, numbering the store
migrations it adds after the default branch's latest.

Run it from the branch, with a clean worktree, instead of `git rebase`:

    shoal run -- python3 scripts/renumber_migrations.py [UPSTREAM]

It first rewrites the branch's own commits so that its migrations take the
numbers after UPSTREAM's latest (`origin/main` by default): it renames their
files and rewrites their entries, `REBUILDS`, `SCHEMA_VERSION` and the
numbers the branch's changed files cite. It then rebases onto UPSTREAM,
merging the migration list where both sides changed it, and writes
`schema.sql` anew in each commit that changes the migrations. A conflict
anywhere else stops the rebase: resolve it, `git add` it, and run the script
again with `--continue`.

It refuses, changing nothing, when the branch changed one of UPSTREAM's
migrations, or when its migrations are not the list's tail.
"""

from __future__ import annotations

import argparse
import os
import shlex
import subprocess
import sys
import tempfile
import tomllib
from dataclasses import dataclass, replace
from pathlib import Path
from typing import Dict, List, Optional

import migration_numbers as numbers
from migration_numbers import Format, MigrationList

STORE = "crates/shoal-store"
LIST = f"{STORE}/src/migrations.rs"
DIRECTORY = f"{STORE}/src/migrations"
SCHEMA = f"{DIRECTORY}/schema.sql"
SCHEMA_TEST = ["cargo", "nextest", "run", "-p", "shoal-store", "-E",
               "test(a_new_database_takes)"]
WRITE_SCHEMA = "SHOAL_WRITE_SCHEMA"
CONTINUE = "python3 scripts/renumber_migrations.py --continue"
# A `git update-index --index-info` line with this mode removes its path.
REMOVED = "0 0000000000000000000000000000000000000000"


class Refused(Exception):
    """The branch is not one this script renumbers; nothing changed."""


class NotStarted(Exception):
    """Git refused to start the rebase, leaving none to continue."""


@dataclass(frozen=True)
class Plan:
    """What a run rewrites, read without side effects."""

    upstream: str
    base: str
    head: str
    commits: List[str]
    renumbering: Dict[int, int]

    @property
    def renames(self) -> bool:
        return any(old != new for old, new in self.renumbering.items())


def main(argv: Optional[List[str]] = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("upstream", nargs="?", default="origin/main",
                        help="the branch to rebase onto (default: origin/main)")
    parser.add_argument("--continue", dest="resume", action="store_true",
                        help="go on with a rebase this script stopped")
    arguments = parser.parse_args(argv)
    os.chdir(git("rev-parse", "--show-toplevel"))
    format = rustfmt(workspace_edition())
    try:
        if not arguments.resume:
            start(plan(arguments.upstream), format)
        return finish_rebase(format, resumed=arguments.resume)
    except NotStarted as failure:
        print(f"renumber_migrations: {failure}", file=sys.stderr)
        return 1
    except Refused as refusal:
        print(f"renumber_migrations: {refusal}", file=sys.stderr)
        return 2


def plan(upstream: str) -> Plan:
    """Check that the branch can be renumbered, and say how."""
    check_worktree()
    upstream_commit = git("rev-parse", "--verify", f"{upstream}^{{commit}}")
    head = git("rev-parse", "HEAD")
    base = git("merge-base", upstream_commit, head)
    commits = branch_commits(base, head)
    base_list, branch = migration_list(base), migration_list(head)
    check_branch(base_list, branch, changed_migration_files(base, head))
    renumbering = renumbering_after(base_list.latest, branch,
                                    migration_list(upstream_commit).latest)
    check_commits(commits, base_list.latest, renumbering)
    return Plan(upstream_commit, base, head, commits, renumbering)


def check_worktree() -> None:
    if rebase_in_progress():
        raise Refused("a rebase is in progress: finish it, or abort it and run this again")
    if git("status", "--porcelain", "--untracked-files=no"):
        raise Refused("the worktree has uncommitted changes")


def branch_commits(base: str, head: str) -> List[str]:
    """The branch's commits after `base`, oldest first, refusing a merge,
    which the rewrite would flatten."""
    if git("rev-list", "--merges", f"{base}..{head}"):
        raise Refused("the branch holds merge commits")
    return git("rev-list", "--reverse", f"{base}..{head}").split()


def check_branch(base: MigrationList, branch: MigrationList, changed_files: List[str]) -> None:
    """Refuse a branch that changed the base's migrations, or whose own are
    not the list's tail."""
    kept = [entry for entry in branch.entries if entry.number <= base.latest]
    if kept != base.entries or changed_files:
        raise Refused("the branch changed migrations its base already has: "
                      + ", ".join(changed_files or ["their entries"]))
    if branch.entries[:len(kept)] != kept:
        raise Refused("the branch's migrations are not the tail of the list")
    added = branch.entries[len(kept):]
    if [entry.number for entry in added] != sorted({entry.number for entry in added}):
        raise Refused("the branch's migrations are not in version order")


def renumbering_after(base_latest: int, branch: MigrationList,
                      upstream_latest: int) -> Dict[int, int]:
    """The new number of each migration the branch adds: the versions after
    the upstream's latest, in the branch's order."""
    added = [entry.number for entry in branch.entries if entry.number > base_latest]
    return {old: max(upstream_latest, base_latest) + 1 + index
            for index, old in enumerate(added)}


def check_commits(commits: List[str], base_latest: int, renumbering: Dict[int, int]) -> None:
    """Refuse a branch with a commit that numbers a migration the branch's
    head no longer has, which renumbering would leave behind."""
    for commit in commits:
        listed = migration_list(commit)
        stray = [entry.number for entry in listed.entries
                 if entry.number > base_latest and entry.number not in renumbering]
        if stray:
            raise Refused(f"commit {commit[:12]} adds migration {stray[0]}, which the "
                          "branch later drops: squash it away first")


def start(planned: Plan, format: Format) -> None:
    """Renumber the branch's commits, then start the rebase onto the
    upstream."""
    if planned.renames:
        described = ", ".join(f"{old} → {new}" for old, new in planned.renumbering.items())
        print(f"Renumbering the branch's migrations: {described}")
        tip = rewritten_branch(planned, format)
        git("reset", "--keep", tip)
        print(f"The branch was {planned.head}; `git reset --keep {planned.head}` restores it.")
    status = rebase(["--onto", planned.upstream, "--exec", schema_step(),
                     "--reschedule-failed-exec", planned.base])
    if status != 0 and not rebase_in_progress():
        raise NotStarted(f"git rebase failed before it started (exit {status}); "
                         f"`git reset --keep {planned.head}` restores the branch")


def rewritten_branch(planned: Plan, format: Format) -> str:
    """The branch's commits rewritten with the plan's numbers, as the new
    tip; the worktree and refs stay as they are."""
    parent = planned.base
    with tempfile.TemporaryDirectory() as directory:
        index = {**os.environ, "GIT_INDEX_FILE": str(Path(directory) / "index")}
        for commit in planned.commits:
            tree = renumbered_tree(commit, planned, index, format)
            parent = recommitted(commit, tree, parent)
    return parent


def renumbered_tree(commit: str, planned: Plan, index: Dict[str, str], format: Format) -> str:
    """The tree of `commit` with the branch's migrations renumbered in each
    file the branch changed by then."""
    git("read-tree", commit, env=index)
    # Removals go first: a renamed file can take the path another one
    # leaves, which a later removal would otherwise drop.
    removals, additions = [], []
    for mode, blob, path in changed_blobs(planned.base, commit):
        content = git_bytes("cat-file", "blob", blob)
        renumbered = renumbered_file(path, content, planned.renumbering, format)
        new_path = renamed_path(path, planned.renumbering)
        if renumbered == content and new_path == path:
            continue
        new_blob = git("hash-object", "-w", "--stdin", input=renumbered)
        if new_path != path:
            removals.append(f"{REMOVED}\t{path}")
        additions.append(f"{mode} {new_blob}\t{new_path}")
    changes = removals + additions
    if changes:
        git("update-index", "-z", "--index-info", input="\0".join(changes).encode() + b"\0",
            env=index)
    return git("write-tree", env=index)


def renamed_path(path: str, renumbering: Dict[int, int]) -> str:
    """Where a migration file the branch added moves to."""
    if not path.startswith(f"{DIRECTORY}/"):
        return path
    return numbers.renamed_file(path, renumbering)


def renumbered_file(path: str, content: bytes, renumbering: Dict[int, int],
                    format: Format) -> bytes:
    """`content` of `path` with the branch's migration numbers renumbered;
    a file that is not UTF-8 stays as it is."""
    try:
        text = content.decode()
    except UnicodeDecodeError:
        return content
    if path != LIST:
        return numbers.renumbered_citations(text, renumbering).encode()
    # The list's own regions come from the parsed list, so that no number is
    # renumbered twice.
    listed = numbers.parse(text)
    cited = replace(listed, text=numbers.renumbered_citations(listed.text, renumbering))
    return numbers.renumbered(cited, renumbering).render(format).encode()


def changed_blobs(base: str, commit: str) -> List[tuple]:
    """The mode, blob and path of each file `commit` adds or changes since
    `base`."""
    paths = git("diff", "--name-only", "-z", "--no-renames", "--diff-filter=AMT",
                base, commit).split("\0")
    paths = [path for path in paths if path]
    if not paths:
        return []
    listed = git("ls-tree", "-z", commit, "--", *paths).split("\0")
    entries = []
    for line in filter(None, listed):
        meta, path = line.split("\t", 1)
        mode, kind, blob = meta.split()
        if kind == "blob":
            entries.append((mode, blob, path))
    return entries


def recommitted(commit: str, tree: str, parent: str) -> str:
    """`commit` with `tree` on `parent`, keeping its author, committer and
    message."""
    fields = git("log", "-1", "--format=%an%x00%ae%x00%ad%x00%cn%x00%ce%x00%cd",
                 "--date=raw", commit).split("\0")
    identity = dict(zip(
        ["GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL", "GIT_AUTHOR_DATE",
         "GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL", "GIT_COMMITTER_DATE"], fields))
    raw = git_bytes("cat-file", "commit", commit)
    message = raw.split(b"\n\n", 1)[1] if b"\n\n" in raw else b""
    return git("commit-tree", tree, "-p", parent, "-F", "-", input=message,
               env={**os.environ, **identity})


def schema_step() -> str:
    """The command the rebase runs after each commit: one that changes the
    migrations has `schema.sql` written anew, checked and amended in."""
    test = shlex.join(SCHEMA_TEST)
    return (f"git diff --quiet HEAD^ HEAD -- {LIST} {DIRECTORY} || "
            f"{{ echo \"Writing {SCHEMA} anew\"; "
            f"{WRITE_SCHEMA}=1 {test} >/dev/null 2>&1; {test} && "
            f"{{ git diff --quiet -- {SCHEMA} || "
            f"git commit --quiet --amend --no-edit -- {SCHEMA}; }}; }}")


def finish_rebase(format: Format, resumed: bool) -> int:
    """Go on with the rebase until it ends, merging the migration list and
    `schema.sql` wherever they conflict. Stop at any other conflict, and at
    a stop without one, such as a failed schema step, unless the user
    `resumed` after fixing it."""
    while rebase_in_progress():
        conflicts = unmerged_paths()
        if not conflicts and not resumed:
            print("The rebase stopped: fix what its output names, then run "
                  f"`{CONTINUE}`.", file=sys.stderr)
            return 1
        left = unresolved(conflicts, format)
        if left:
            print("The rebase stopped at conflicts outside the migration list:\n  "
                  + "\n  ".join(left)
                  + f"\nResolve them, `git add` them, and run `{CONTINUE}`.", file=sys.stderr)
            return 1
        resumed = False
        rebase(["--continue"])
    return 0


def unresolved(conflicts: List[str], format: Format) -> List[str]:
    """Resolve the migration list and `schema.sql` among `conflicts`, and
    return the conflicts left to the user."""
    left = list(conflicts)
    if LIST in left and merge_list(format):
        left.remove(LIST)
    if SCHEMA in left:
        # The schema step writes it anew once the commit is made.
        git("checkout", "--ours", "--", SCHEMA)
        git("add", "--", SCHEMA)
        left.remove(SCHEMA)
    return left


def merge_list(format: Format) -> bool:
    """Resolve the conflicted migration list from its three sides, whose
    migrations no longer share numbers; False leaves it to the user."""
    sides = [git("show", f":{stage}:{LIST}", strip=False) for stage in (1, 2, 3)]
    try:
        text = numbers.merged(*sides, merge_text=merged_text, format=format)
    except (numbers.Conflict, numbers.Unreadable) as problem:
        print(f"{LIST}: {problem}", file=sys.stderr)
        return False
    Path(LIST).write_text(text)
    git("add", "--", LIST)
    return True


def merged_text(base: str, ours: str, theirs: str) -> Optional[str]:
    """`git merge-file`'s merge of three texts, or None on a conflict."""
    with tempfile.TemporaryDirectory() as directory:
        paths = []
        for name, text in (("ours", ours), ("base", base), ("theirs", theirs)):
            path = Path(directory) / name
            path.write_text(text)
            paths.append(str(path))
        merged = subprocess.run(["git", "merge-file", "-p", *paths], capture_output=True,
                                text=True)
    return merged.stdout if merged.returncode == 0 else None


def workspace_edition() -> str:
    """The Rust edition the workspace's packages share, which rustfmt lays
    their files out by."""
    manifest = tomllib.loads(Path("Cargo.toml").read_text())
    return manifest["workspace"]["package"]["edition"]


def rustfmt(edition: str) -> Format:
    def format(text: str) -> str:
        result = subprocess.run(["rustfmt", "--edition", edition], input=text,
                                capture_output=True, text=True)
        if result.returncode != 0:
            raise SystemExit(f"rustfmt failed:\n{result.stderr.strip()}")
        return result.stdout
    return format


def migration_list(commit: str) -> MigrationList:
    try:
        return numbers.parse(git("show", f"{commit}:{LIST}", strip=False))
    except numbers.Unreadable as problem:
        raise Refused(f"{LIST} at {commit[:12]}: {problem}") from problem


def changed_migration_files(base: str, head: str) -> List[str]:
    """The base's migration files the branch changed or removed."""
    changed = git("diff", "--name-only", "--no-renames", "--diff-filter=DMT", base, head,
                  "--", DIRECTORY).split()
    return [path for path in changed if path.endswith(".sql") and path != SCHEMA]


def unmerged_paths() -> List[str]:
    return sorted(set(git("diff", "--name-only", "--diff-filter=U").split()))


def rebase_in_progress() -> bool:
    return any(Path(git("rev-parse", "--git-path", name)).exists()
               for name in ("rebase-merge", "rebase-apply"))


def rebase(arguments: List[str]) -> int:
    """Run `git rebase`, its output on the terminal, without an editor."""
    return subprocess.run(["git", "-c", "core.editor=true", "rebase", *arguments]).returncode


def git(*arguments: str, input=None, env=None, strip: bool = True) -> str:
    output = git_bytes(*arguments, input=input, env=env).decode()
    return output.strip() if strip else output


def git_bytes(*arguments: str, input=None, env=None) -> bytes:
    if isinstance(input, str):
        input = input.encode()
    result = subprocess.run(["git", *arguments], input=input, env=env, capture_output=True)
    if result.returncode != 0:
        raise SystemExit(f"git {' '.join(arguments)} failed:\n{result.stderr.decode().strip()}")
    return result.stdout


if __name__ == "__main__":
    sys.exit(main())
