#!/usr/bin/env python3
"""Rebase the current branch onto the default branch, numbering the
migrations it adds to each schema after the default branch's latest of that
schema.

Run it from the branch, with a clean worktree, instead of `git rebase`:

    shoal run -- python3 scripts/renumber_migrations.py [UPSTREAM]

A schema is declared by the `src/migrations.rs` of its package under
`crates/`, beside its migrations' files and its generated `schema.sql`, and
numbers its migrations in its own sequence.

The script first rewrites the branch's own commits so that the migrations it
adds to each schema take the numbers after UPSTREAM's latest of that schema
(`origin/main` by default): it renames their files and rewrites their
entries, the schema's rebuilds and version, and the numbers the branch's
changed files cite. A citation names its schema, as in "hub migration 23",
or else cites the schema of the package it lies in, or core's outside every
schema's package. The script then rebases onto UPSTREAM, merging each
migration list where both sides changed it, and writes each schema's
`schema.sql` anew in each commit that changes its migrations. A conflict
anywhere else stops the rebase: resolve it, `git add` it, and run the script
again with `--continue`.

It refuses, changing nothing, when the branch changed one of UPSTREAM's
migrations, or when the migrations it adds to a schema are not the tail of
its list.
"""

from __future__ import annotations

import argparse
import os
import re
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

# The package of core's schema, whose numbers a citation outside every
# schema's package cites.
CORE = "crates/shoal-store"
DECLARATION = re.compile(r"^(crates/[^/]+)/src/migrations(?:\.rs|/schema\.sql)$")
WRITE_SCHEMA = "SHOAL_WRITE_SCHEMA"
CONTINUE = "python3 scripts/renumber_migrations.py --continue"
# A `git update-index --index-info` line with this mode removes its path.
REMOVED = "0 0000000000000000000000000000000000000000"


@dataclass(frozen=True)
class Schema:
    """The files of a schema: those of the package that declares it."""

    package: str

    @property
    def list(self) -> str:
        return f"{self.package}/src/migrations.rs"

    @property
    def directory(self) -> str:
        return f"{self.package}/src/migrations"

    @property
    def generated(self) -> str:
        return f"{self.directory}/schema.sql"

    def holds(self, path: str) -> bool:
        return path.startswith(f"{self.package}/")

    def test(self) -> List[str]:
        """The test that checks the generated schema, which writes it anew
        with `WRITE_SCHEMA` set."""
        return ["cargo", "nextest", "run", "-p", Path(self.package).name, "-E",
                "test(a_new_database_takes)"]


class Refused(Exception):
    """The branch is not one this script renumbers; nothing changed."""


class NotStarted(Exception):
    """Git refused to start the rebase, leaving none to continue."""


@dataclass(frozen=True)
class Renumbering:
    """The new number of each migration the branch adds to a schema."""

    schema: Schema
    name: str
    numbers: Dict[int, int]


@dataclass(frozen=True)
class Plan:
    """What a run rewrites, read without side effects."""

    upstream: str
    base: str
    head: str
    commits: List[str]
    # Every schema the branch's head declares.
    renumberings: List[Renumbering]
    # Every schema the branch's head or the upstream declares, whose
    # generated schema the rebase writes anew, core's first: the check of
    # another schema's also compares core's.
    schemas: List[Schema]

    @property
    def renames(self) -> bool:
        return any(old != new for renumbering in self.renumberings
                   for old, new in renumbering.numbers.items())

    @property
    def by_name(self) -> Dict[str, Dict[int, int]]:
        return {renumbering.name: renumbering.numbers for renumbering in self.renumberings}

    def owner(self, path: str) -> Renumbering:
        """The renumbering of the schema whose package holds `path`, else
        core's."""
        held = [renumbering for renumbering in self.renumberings
                if renumbering.schema.holds(path)]
        core = [renumbering for renumbering in self.renumberings
                if renumbering.schema.package == CORE]
        return (held or core)[0]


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
    declared = schemas_at(head)
    renumberings = [renumbering_of(schema, base, head, upstream_commit, commits)
                    for schema in declared]
    schemas = sorted(set(declared) | set(schemas_at(upstream_commit)),
                     key=lambda schema: (schema.package != CORE, schema.package))
    return Plan(upstream_commit, base, head, commits, renumberings, schemas)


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


def schemas_at(commit: str) -> List[Schema]:
    """The schemas `commit` declares."""
    paths = git("ls-tree", "-r", "--name-only", commit, "--", "crates").split("\n")
    return [Schema(match.group(1)) for match in map(DECLARATION.match, paths)
            if match and match.group(0).endswith(".rs")]


def renumbering_of(schema: Schema, base: str, head: str, upstream: str,
                   commits: List[str]) -> Renumbering:
    """How the branch's migrations of `schema` renumber, refusing a branch
    this would not renumber correctly."""
    branch = migration_list(schema, head)
    if not exists(base, schema.list):
        # The branch declares the schema, so no other branch numbers it.
        return Renumbering(schema, branch.name, {})
    base_list = migration_list(schema, base)
    check_branch(schema, base_list, branch, changed_migration_files(schema, base, head))
    upstream_latest = (migration_list(schema, upstream).latest if exists(upstream, schema.list)
                       else base_list.latest)
    renumbering = renumbering_after(base_list.latest, branch, upstream_latest)
    check_commits(schema, commits, base_list.latest, renumbering)
    return Renumbering(schema, branch.name, renumbering)


def check_branch(schema: Schema, base: MigrationList, branch: MigrationList,
                 changed_files: List[str]) -> None:
    """Refuse a branch that changed the base's migrations of `schema`, or
    whose own are not its list's tail."""
    kept = [entry for entry in branch.entries if entry.number <= base.latest]
    if kept != base.entries or changed_files:
        changed = changed_files or [f"their entries in {schema.list}"]
        raise Refused(f"the branch changed migrations of the {branch.name} schema its base "
                      "already has: " + ", ".join(changed))
    if branch.entries[:len(kept)] != kept:
        raise Refused(f"the branch's migrations are not the tail of {schema.list}")
    added = branch.entries[len(kept):]
    if [entry.number for entry in added] != sorted({entry.number for entry in added}):
        raise Refused(f"the branch's migrations in {schema.list} are not in version order")


def renumbering_after(base_latest: int, branch: MigrationList,
                      upstream_latest: int) -> Dict[int, int]:
    """The new number of each migration the branch adds: the versions after
    the upstream's latest, in the branch's order."""
    added = [entry.number for entry in branch.entries if entry.number > base_latest]
    return {old: max(upstream_latest, base_latest) + 1 + index
            for index, old in enumerate(added)}


def check_commits(schema: Schema, commits: List[str], base_latest: int,
                  renumbering: Dict[int, int]) -> None:
    """Refuse a branch with a commit that numbers a migration the branch's
    head no longer has, which renumbering would leave behind."""
    for commit in commits:
        listed = migration_list(schema, commit)
        stray = [entry.number for entry in listed.entries
                 if entry.number > base_latest and entry.number not in renumbering]
        if stray:
            raise Refused(f"commit {commit[:12]} adds {listed.name} migration {stray[0]}, "
                          "which the branch later drops: squash it away first")


def start(planned: Plan, format: Format) -> None:
    """Renumber the branch's commits, then start the rebase onto the
    upstream."""
    if planned.renames:
        described = "; ".join(
            f"{renumbering.name} " + ", ".join(f"{old} → {new}"
                                               for old, new in renumbering.numbers.items())
            for renumbering in planned.renumberings if renumbering.numbers)
        print(f"Renumbering the branch's migrations: {described}")
        tip = rewritten_branch(planned, format)
        git("reset", "--keep", tip)
        print(f"The branch was {planned.head}; `git reset --keep {planned.head}` restores it.")
    status = rebase(["--onto", planned.upstream, "--exec", schema_step(planned.schemas),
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
        renumbered = renumbered_file(path, content, planned, format)
        new_path = renamed_path(path, planned.owner(path))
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


def renamed_path(path: str, owner: Renumbering) -> str:
    """Where a migration file the branch added moves to."""
    if not path.startswith(f"{owner.schema.directory}/"):
        return path
    return numbers.renamed_file(path, owner.numbers)


def renumbered_file(path: str, content: bytes, planned: Plan, format: Format) -> bytes:
    """`content` of `path` with the branch's migration numbers renumbered;
    a file that is not UTF-8 stays as it is."""
    try:
        text = content.decode()
    except UnicodeDecodeError:
        return content
    owner = planned.owner(path)
    if path != owner.schema.list:
        return numbers.renumbered_citations(text, planned.by_name, owner.name).encode()
    # The list's own regions come from the parsed list, so that no number is
    # renumbered twice.
    listed = numbers.parse(text)
    cited = numbers.renumbered_citations(listed.text, planned.by_name, owner.name)
    return numbers.renumbered(replace(listed, text=cited), owner.numbers).render(format).encode()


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


def schema_step(schemas: List[Schema]) -> str:
    """The command the rebase runs after each commit: each of `schemas`
    whose migrations the commit changes has its `schema.sql` written anew,
    checked and amended in."""
    return " && ".join(f"{{ {written_anew(schema)}; }}" for schema in schemas)


def written_anew(schema: Schema) -> str:
    test = shlex.join(schema.test())
    return (f"git diff --quiet HEAD^ HEAD -- {schema.list} {schema.directory} || "
            f"{{ echo \"Writing {schema.generated} anew\"; "
            f"{WRITE_SCHEMA}=1 {test} >/dev/null 2>&1; {test} && "
            f"{{ git diff --quiet -- {schema.generated} || "
            f"git commit --quiet --amend --no-edit -- {schema.generated}; }}; }}")


def finish_rebase(format: Format, resumed: bool) -> int:
    """Go on with the rebase until it ends, merging the migration lists and
    generated schemas wherever they conflict. Stop at any other conflict,
    and at a stop without one, such as a failed schema step, unless the user
    `resumed` after fixing it."""
    while rebase_in_progress():
        conflicts = unmerged_paths()
        if not conflicts and not resumed:
            print("The rebase stopped: fix what its output names, then run "
                  f"`{CONTINUE}`.", file=sys.stderr)
            return 1
        left = unresolved(conflicts, format)
        if left:
            print("The rebase stopped at conflicts outside the migration lists:\n  "
                  + "\n  ".join(left)
                  + f"\nResolve them, `git add` them, and run `{CONTINUE}`.", file=sys.stderr)
            return 1
        resumed = False
        rebase(["--continue"])
    return 0


def unresolved(conflicts: List[str], format: Format) -> List[str]:
    """Resolve the migration lists and generated schemas among `conflicts`,
    and return the conflicts left to the user."""
    left = []
    for path in conflicts:
        declaration = DECLARATION.match(path)
        if not declaration:
            left.append(path)
        elif path == Schema(declaration.group(1)).generated:
            # The schema step writes it anew once the commit is made.
            git("checkout", "--ours", "--", path)
            git("add", "--", path)
        elif not merge_list(path, format):
            left.append(path)
    return left


def merge_list(path: str, format: Format) -> bool:
    """Resolve the conflicted migration list at `path` from its three
    sides, whose migrations no longer share numbers; False leaves it to the
    user."""
    sides = [git("show", f":{stage}:{path}", strip=False) for stage in (1, 2, 3)]
    try:
        text = numbers.merged(*sides, merge_text=merged_text, format=format)
    except (numbers.Conflict, numbers.Unreadable) as problem:
        print(f"{path}: {problem}", file=sys.stderr)
        return False
    Path(path).write_text(text)
    git("add", "--", path)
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


def migration_list(schema: Schema, commit: str) -> MigrationList:
    try:
        return numbers.parse(git("show", f"{commit}:{schema.list}", strip=False))
    except numbers.Unreadable as problem:
        raise Refused(f"{schema.list} at {commit[:12]}: {problem}") from problem


def exists(commit: str, path: str) -> bool:
    return subprocess.run(["git", "cat-file", "-e", f"{commit}:{path}"],
                          capture_output=True).returncode == 0


def changed_migration_files(schema: Schema, base: str, head: str) -> List[str]:
    """The base's migration files of `schema` the branch changed or
    removed."""
    changed = git("diff", "--name-only", "--no-renames", "--diff-filter=DMT", base, head,
                  "--", schema.directory).split()
    return [path for path in changed if path.endswith(".sql") and path != schema.generated]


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
