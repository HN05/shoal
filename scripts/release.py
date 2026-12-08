#!/usr/bin/env python3
"""Prepare a release PR, then publish its merged version using your Shoal login."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import time
import tomllib
from urllib.error import HTTPError
from urllib.request import Request, urlopen
import release_notes
from release_metadata import (commit_id, http_error_message, manifest_version, pull_branch,
                               tag_version, version_parts as parts, version_tag)

ROOT = Path(__file__).resolve().parent.parent


def run(*args, capture=False, input=None):
    return subprocess.run(args, cwd=ROOT, check=True, text=True, input=input,
                          stdout=subprocess.PIPE if capture else None).stdout


def git(*args):
    return run("git", *args, capture=True).strip()


def versions(manifest, lock):
    version = manifest_version(tomllib.loads(manifest))
    local = [p for p in tomllib.loads(lock)["package"]
             if p["name"] == "shoal" and "source" not in p]
    if len(local) != 1 or local[0]["version"] != version:
        raise ValueError("expected matching local Shoal versions in Cargo.toml and Cargo.lock")
    parts(version)
    return version


def bump(manifest, lock, requested, occupied):
    current = versions(manifest, lock)
    major, minor, patch = parts(current)
    if not requested:
        patch += 1
        while f"v{major}.{minor}.{patch}" in occupied:
            patch += 1
        requested = f"{major}.{minor}.{patch}"
    if parts(requested) <= parts(current):
        raise ValueError(f"version must be newer than {current}")
    if f"v{requested}" in occupied:
        raise ValueError("version already has a tag or release branch")
    manifest, count = re.subn(r'(\[workspace\.package\][\s\S]*?^version\s*=\s*)"[^"]+"',
                             lambda m: m[1] + f'"{requested}"', manifest, count=1, flags=re.M)
    # The local packages at Shoal's version are those that inherit it.
    lock, lock_count = re.subn(r'(\[\[package\]\]\nname = "[^"]+"\nversion = )"'
                              + re.escape(current) + r'"(?!\nsource)',
                              lambda m: m[1] + f'"{requested}"', lock)
    if count != 1 or lock_count < 1 or versions(manifest, lock) != requested:
        raise ValueError("could not safely update package versions")
    return requested, manifest, lock


# The commit statuses of main's required checks, named as ci.yml's jobs post them.
# A tested commit whose ci.yml predates a check, as a resumed older tag's can,
# requires only the checks its own workflow defines (required_checks).
REQUIRED_CHECKS = ("ci / rust (fmt, clippy, test) (push)",
                   "ci / scripts (checks, script tests) (push)",
                   "ci / crates (each crate alone on musl, musl tests) (push)",
                   "ci / macos (build, tests of macOS code) (push)")
# Release version commits start with this subject, and ci.yml runs no checks on them.
VERSION_COMMIT = "chore: prepare release v"
CI_WORKFLOW = ".forgejo/workflows/ci.yml"
CI_POLL_SECONDS = 30


def validate(commit):
    """Accept a release tree on *commit*; return the main commit whose CI vouches for it."""
    tested = tested_commit(commit)
    await_passed_ci(tested, required_checks(git("show", f"{tested}:{CI_WORKFLOW}")))
    check_only_versions_changed(tested)
    check_versions_build()
    return tested


def check_only_versions_changed(tested):
    """Refuse a checkout that differs from *tested* in more than a version bump."""
    manifest, lock = (ROOT / "Cargo.toml").read_text(), (ROOT / "Cargo.lock").read_text()
    changed = set(git("diff", "--name-only", tested).splitlines())
    bumped = bump(run("git", "show", f"{tested}:Cargo.toml", capture=True),
                  run("git", "show", f"{tested}:Cargo.lock", capture=True),
                  versions(manifest, lock), set())[1:]
    if not changed <= {"Cargo.toml", "Cargo.lock"} or bumped != (manifest, lock):
        raise ValueError(f"the release changes more than the versions of main commit {tested}")


def check_versions_build():
    """Check the checkout, which differs from the tested tree only in its versions."""
    run("cargo", "fmt", "--all", "--check")
    run("env", "CARGO_BUILD_WARNINGS=deny", "cargo", "clippy", "--locked", "--all-targets")


def tested_commit(commit):
    """The first-parent ancestor of *commit*, or *commit* itself, that is no version commit."""
    while git("log", "-1", "--format=%s", commit).startswith(VERSION_COMMIT):
        commit = git("rev-parse", f"{commit}^")
    return commit


def check_label(check):
    """The label a required check's job takes from the gate's output, such as
    `fmt, clippy, test` for `ci / rust (fmt, clippy, test) (push)`."""
    return re.fullmatch(r"ci / \S+ [(](.*)[)] [(]push[)]", check)[1]


def required_checks(workflow):
    """The required checks that *workflow*, a commit's ci.yml, posts: those whose
    label its gate outputs."""
    return tuple(check for check in REQUIRED_CHECKS
                 if re.search(rf"^ +\w+: {re.escape(check_label(check))}$", workflow, re.M))


def await_passed_ci(commit, required):
    """Wait while a check of *required* on *commit* is pending; fail unless each passed.

    The wait has no limit of its own: main's CI can queue behind other runs for
    hours, and the runner's job timeout ends a wait that never would."""
    while True:
        # Every push to main runs CI, but ci.yml posts these checks only once
        # its gate has finished, so a missing one is still to come.
        states = {check: state for check, state in ci_states(commit).items()
                  if check in required}
        failed = [f"{check} is {state}" for check, state in states.items()
                  if state not in ("success", "pending")]
        if failed:
            raise ValueError(f"main commit {commit} has not passed CI: {'; '.join(failed)}")
        waiting = [f"{check} is {states.get(check, 'missing')}" for check in required
                   if states.get(check) != "success"]
        if not waiting:
            return
        print(f"Waiting for CI on {commit}: {'; '.join(waiting)}", flush=True)
        time.sleep(CI_POLL_SECONDS)


def ci_states(commit):
    """Map each check context on *commit* to its latest state."""
    repository = os.environ.get("RELEASE_REPOSITORY", "HN05/shoal")
    statuses = forge(f"/repos/{repository}/commits/{commit}/status")["statuses"] or []
    return {status["context"]: status["status"] for status in statuses}


def api(path, data=None, authenticated=True):
    base = os.environ.get("RELEASE_API_URL", "https://git.henriknordvik.com/api/v1").rstrip("/")
    token = os.environ.get("RELEASE_AUTOMATION_TOKEN")
    headers = {"Content-Type": "application/json"}
    if token and authenticated:
        headers["Authorization"] = f"token {token}"
    request = Request(base + path, data=json.dumps(data).encode() if data is not None else None,
                      headers=headers)
    with urlopen(request, timeout=60) as response:
        body = response.read()
        return json.loads(body) if body else None


def shoal_api(path, data=None):
    """Call the forge API *path*, sending *data* if given, with the user's login through Shoal."""
    if data is None:
        return json.loads(run("shoal", "forge", "api", path.lstrip("/"), "--json", capture=True))
    return json.loads(run("shoal", "forge", "api", path.lstrip("/"), "--input", "-", "--json",
                          input=json.dumps(data), capture=True))


def forge(path, data=None):
    """Call the forge API *path* as the workflow's token in CI, else as the user through Shoal."""
    return (api if os.environ.get("RELEASE_AUTOMATION_TOKEN") else shoal_api)(path, data)


def prepare(requested, dry_run, automated=False):
    if git("status", "--porcelain"):
        raise ValueError("commit or stash changes before preparing a release")
    run("git", "fetch", "origin", "+refs/heads/*:refs/remotes/origin/*", "--tags")
    if git("rev-parse", "HEAD") != git("rev-parse", "origin/main"):
        raise ValueError("start from the current origin/main commit")
    occupied = set(git("tag", "--list", "v*").splitlines())
    for ref in git("for-each-ref", "--format=%(refname)", "refs/heads/release/",
                   "refs/remotes/origin/release/").splitlines():
        occupied.add(ref.split("/release/", 1)[1])
    version = bump((ROOT / "Cargo.toml").read_text(),
                   (ROOT / "Cargo.lock").read_text(), requested, occupied)[0]
    if dry_run:
        print(f"Would prepare {release_branch(version)} from origin/main")
        return
    branch = release_branch(version)
    run("git", "switch", "-c", branch)
    tested = commit_version(version)
    run("git", "push", "-u", "origin", branch)
    if automated:
        return open_release_pr(os.environ["RELEASE_REPOSITORY"], version, tested)
    repository = os.environ.get("RELEASE_REPOSITORY", "HN05/shoal")
    shoal_api(f"/repos/{repository}/pulls", {
        "title": f"Release v{version}", "base": "main", "head": branch,
        "body": f"Prepare Shoal {version}. Both Cargo versions are updated.\n\n"
                f"CI passed on main at {tested}; formatting and Clippy pass with the new "
                "versions.\n\n"
                f"After merging, run `python3 scripts/release.py publish {version}`. "
                "Alternatively use Actions → release for the fully automated process.\n",
    })


def open_release_pr(repository, version, tested):
    """Open the PR of *version*'s release branch, whose CI passed on main at *tested*."""
    return api(f"/repos/{repository}/pulls", {
        "title": f"Release v{version}", "base": "main", "head": release_branch(version),
        "body": f"Prepare Shoal {version}. CI passed on main at {tested}; "
                "formatting and Clippy pass with the new versions. "
                "The Release workflow will merge this version change and publish it automatically.",
    })


def release_branch(version):
    return f"release/v{version}"


def commit_version(version):
    """Commit *version* onto the checked-out main commit once it validates.

    Return the main commit whose CI vouches for it."""
    _, manifest, lock = bump((ROOT / "Cargo.toml").read_text(),
                             (ROOT / "Cargo.lock").read_text(), version, set())
    (ROOT / "Cargo.toml").write_text(manifest)
    (ROOT / "Cargo.lock").write_text(lock)
    tested = validate(git("rev-parse", "HEAD"))
    run("git", "add", "Cargo.toml", "Cargo.lock")
    run("git", "commit", "-m", f"{VERSION_COMMIT}{version}")
    return tested


def keep_on_main(version, repository, number):
    """Rebuild the release PR's version commit on main until main stays where it was validated.

    Validation waits for main's CI, and main often moves on meanwhile. Merging
    onto a moved main creates a tree nobody validated, so publishing would wait
    for CI after the merge, where a timeout leaves main's version untagged."""
    while main := moved_main():
        print(f"main moved on to {main}; rebuilding the version commit on it", flush=True)
        await_pull_head(repository, number, rebuild_version_commit(version, main))


def moved_main():
    """The current main commit when the checked-out version commit is not on it, else None."""
    run("git", "fetch", "origin", "+refs/heads/main:refs/remotes/origin/main")
    main = git("rev-parse", "origin/main")
    return None if git("rev-parse", "HEAD^") == main else main


def rebuild_version_commit(version, main):
    """Rebuild the release branch's version commit on *main*, push it and return it."""
    pushed = git("rev-parse", "HEAD")
    branch = release_branch(version)
    run("git", "switch", "--no-track", "-C", branch, main)
    commit_version(version)
    run("git", "push", f"--force-with-lease=refs/heads/{branch}:{pushed}", "origin",
        f"HEAD:refs/heads/{branch}")
    return git("rev-parse", "HEAD")


def await_pull_head(repository, number, sha):
    """Wait until the forge shows *sha* as PR *number*'s head, which it updates after a push."""
    for _ in range(30):
        if api(f"/repos/{repository}/pulls/{number}")["head"]["sha"] == sha:
            return
        time.sleep(2)
    raise ValueError(f"PR #{number} does not show the pushed head {sha}")


def verify_release_commit(sha, version):
    """Verify that *sha* is the versioned commit that will be published."""
    git("merge-base", "--is-ancestor", sha, "origin/main")
    if git("rev-parse", "HEAD") != sha:
        raise ValueError("check out the release commit before publishing")
    if versions(git("show", f"{sha}:Cargo.toml"), git("show", f"{sha}:Cargo.lock")) != version:
        raise ValueError("requested version is not merged into main")


def publish(version, dry_run, merged_commit=None, validated_tree=None):
    """Tag and release *version*, validating it unless *validated_tree* is its tree."""
    parts(version)
    if git("status", "--porcelain"):
        raise ValueError("commit or stash changes before publishing a release")
    run("git", "fetch", "origin", "+refs/heads/main:refs/remotes/origin/main", "--tags")
    sha = merged_commit or git("rev-parse", "origin/main")
    # Validate what will actually be tagged, not the caller's old checkout.
    verify_release_commit(sha, version)
    tag = version_tag(version)
    existing = git("tag", "--list", tag)
    if existing and git("rev-parse", f"refs/tags/{tag}^{{commit}}") != sha:
        raise ValueError("release tag already points elsewhere; it will not be moved")
    if dry_run:
        print(f"Would publish {tag} at {sha}")
        return
    if git("rev-parse", f"{sha}^{{tree}}") != validated_tree:
        validate(sha)
    if not existing:
        run("git", "tag", "-a", tag, sha, "-m", f"Shoal {version}")
    run("git", "push", "origin", f"refs/tags/{tag}")
    create_release(version)


def create_release(version):
    repository = os.environ.get("RELEASE_REPOSITORY", "HN05/shoal")
    server = os.environ.get("RELEASE_API_URL", "https://git.henriknordvik.com/api/v1")
    url = server.rstrip("/").removesuffix("/api/v1") + "/" + repository
    tag = version_tag(version)
    try:
        existing = api(f"/repos/{repository}/releases/tags/{tag}", authenticated=False)
    except HTTPError as error:
        if error.code != 404:
            raise
        error.close()
    else:
        if existing.get("tag_name") != tag:
            raise ValueError("existing release does not match the requested tag")
        print(f"Forgejo release {tag} already exists")
        return
    body = release_notes.generate(
        tag, git,
        lambda path: api(f"/repos/{repository}{path}", authenticated=False), url, repository)
    # CI calls repository endpoints directly; no user-profile/login API is needed.
    forge(f"/repos/{repository}/releases", {
        "name": f"Shoal {version}", "tag_name": f"v{version}",
        "body": body, "draft": False, "prerelease": False,
    })


def merged_release(pr, repository, number):
    """Accept only the server-confirmed merge of this repository's release PR."""
    if (pr.get("merged") is not True or pr.get("number") != number or number < 1
            or pr.get("base", {}).get("ref") != "main"
            or pr.get("base", {}).get("repo", {}).get("full_name") != repository
            or pr.get("head", {}).get("repo", {}).get("full_name") != repository):
        raise ValueError("expected a merged release PR from this repository into main")
    branch = pull_branch(pr, repository, number)
    if not branch.startswith("release/v"):
        raise ValueError("expected a release/vMAJOR.MINOR.PATCH branch")
    version = tag_version(branch.removeprefix("release/"))
    sha = commit_id(pr.get("merge_commit_sha", ""))
    return version, sha


def publish_merged(pr, repository, number, validated_tree):
    version, sha = merged_release(pr, repository, number)
    # The merge API may create a new commit on main that was not in the
    # workflow's initial clone. Fetch it before checking out the server result.
    run("git", "fetch", "origin", "+refs/heads/main:refs/remotes/origin/main", "--tags")
    run("git", "checkout", "--detach", sha)
    publish(version, False, merged_commit=sha, validated_tree=validated_tree)


def resume(version):
    if git("status", "--porcelain"):
        raise ValueError("resume requires a clean checkout")
    run("git", "fetch", "origin", "+refs/heads/main:refs/remotes/origin/main", "--tags")
    sha = released_commit(version)
    run("git", "checkout", "--detach", sha)
    publish(version, False, merged_commit=sha)


def released_commit(version):
    """The commit that releases *version*: its tag's, else main's version commit for it,
    which a release left untagged when it stopped after the merge."""
    tag = version_tag(version)
    if git("tag", "--list", tag):
        return git("rev-parse", f"refs/tags/{tag}^{{commit}}")
    subject = f"{VERSION_COMMIT}{version}"
    for line in git("log", "--first-parent", "--format=%H %s", "origin/main").splitlines():
        sha, _, line_subject = line.partition(" ")
        if line_subject == subject:
            return sha
    raise ValueError(f"main holds no tag or version commit for {version}")


def continue_release(repository, current, requested):
    """Check out the release branch that a run which stopped before its merge
    left, and return its open PR's number, opening the PR when there is none.
    Return None when no such branch is left.

    The branch is *requested*'s, or with no version requested the lowest one
    newer than *current*, main's version."""
    run("git", "fetch", "origin", "+refs/heads/*:refs/remotes/origin/*", "--tags")
    version = left_release(current, requested)
    if version is None:
        return None
    branch = release_branch(version)
    run("git", "switch", "--no-track", "-C", branch, f"origin/{branch}")
    # On a moved main, keep_on_main rebuilds the commit and validates that instead.
    if moved_main() is None:
        validate(git("rev-parse", "HEAD"))
    number = (open_pull(repository, branch) or open_release_pr(
        repository, version, tested_commit(git("rev-parse", "HEAD")))["number"])
    print(f"Continuing {branch} and its PR #{number}", flush=True)
    return number


def left_release(current, requested):
    """The version of the release branch on origin to continue, or None."""
    refs = git("for-each-ref", "--format=%(refname:short)", "refs/remotes/origin/release/")
    newer = [version for ref in refs.splitlines()
             if (version := branch_version(ref.removeprefix("origin/")))
             and parts(version) > parts(current)]
    if requested:
        return requested if requested in newer else None
    return min(newer, key=parts, default=None)


def branch_version(branch):
    """The version a `release/vMAJOR.MINOR.PATCH` branch releases, else None."""
    try:
        return tag_version(branch.removeprefix("release/"))
    except ValueError:
        return None


def open_pull(repository, branch):
    """The number of the open PR that merges *branch* into main, else None."""
    page = 1
    while pulls := api(f"/repos/{repository}/pulls?state=open&limit=50&page={page}"):
        for pr in pulls:
            if (pr["head"]["ref"] == branch and pr["base"]["ref"] == "main"
                    and pr["head"]["repo"]["full_name"] == repository):
                return pr["number"]
        page += 1
    return None


def merge_release_pr(repository, number):
    """Merge the release PR at the checked-out validated commit and return the server's PR."""
    # Pin the merge to the exact validated release commit and respect branch
    # protection. Never use force_merge or merge an unexpected branch update.
    merge = {"Do": "rebase", "head_commit_id": git("rev-parse", "HEAD"),
             "delete_branch_after_merge": True}
    # Forgejo may still be computing mergeability just after PR creation.
    # Retry only its temporary/not-allowed response; protection remains intact.
    for attempt in range(30):
        try:
            api(f"/repos/{repository}/pulls/{number}/merge", merge)
            break
        except HTTPError as error:
            if error.code != 405 or attempt == 29:
                raise
            time.sleep(2)
    return api(f"/repos/{repository}/pulls/{number}")


def release_all(requested):
    current = versions((ROOT / "Cargo.toml").read_text(), (ROOT / "Cargo.lock").read_text())
    if requested and parts(requested) == parts(current):
        resume(requested)
        return
    repository = os.environ["RELEASE_REPOSITORY"]
    number = (continue_release(repository, current, requested)
              or prepare(requested, False, automated=True)["number"])
    version = versions((ROOT / "Cargo.toml").read_text(), (ROOT / "Cargo.lock").read_text())
    keep_on_main(version, repository, number)
    # This tree passed validation; publishing validates again only when the
    # merge changed it, as when main moved on just before the merge.
    validated_tree = git("rev-parse", "HEAD^{tree}")
    merged = merge_release_pr(repository, number)
    publish_merged(merged, repository, number, validated_tree)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    prep = commands.add_parser("prepare", help="bump versions, validate, and open a release PR")
    prep.add_argument("version", nargs="?")
    pub = commands.add_parser("publish", help="validate merged main, tag, and create a Forgejo release")
    pub.add_argument("version")
    for command in (prep, pub):
        command.add_argument("--dry-run", action="store_true")
    automated = commands.add_parser("run", help="CI: prepare, merge, validate, and publish a release")
    automated.add_argument("version", nargs="?")
    args = parser.parse_args()
    try:
        if args.command == "run":
            release_all(args.version)
        else:
            (prepare if args.command == "prepare" else publish)(args.version, args.dry_run)
    except HTTPError as error:
        parser.exit(1, f"Release failed: {http_error_message(error)}\n")
    except (ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Release failed: {error}\n")


if __name__ == "__main__":
    main()
