"""Shared validation, asset names and error handling for the release scripts.

The macOS release job runs these with macOS's own Python 3.9."""
import json
from pathlib import Path
import re
from urllib.error import HTTPError

STABLE_VERSION = r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)"
STABLE_TAG = re.compile("v" + STABLE_VERSION)
TARGETS_FILE = Path(__file__).parents[1] / ".forgejo/scripts/release-targets.txt"


def http_error_message(error: HTTPError):
    """Format an API error, including its JSON response message when present."""
    body = error.read().decode(errors="replace").strip()
    error.close()
    try:
        message = json.loads(body).get("message", body)
    except (AttributeError, json.JSONDecodeError):
        message = body
    detail = f": {message}" if message else ""
    return f"HTTP {error.code} {error.reason}{detail}"


def version_parts(version):
    if not re.fullmatch(STABLE_VERSION, version):
        raise ValueError("expected a stable MAJOR.MINOR.PATCH version without v")
    return tuple(map(int, version.split(".")))


def manifest_version(manifest):
    """Shoal's version in *manifest*, the parsed root Cargo.toml: the shoal
    package inherits it from the workspace with the packages built into it,
    or, at tags made before they shared it, states its own."""
    package = manifest["package"]
    if package["name"] != "shoal":
        raise ValueError("expected the shoal package")
    version = package.get("version")
    if version == {"workspace": True}:
        return manifest["workspace"]["package"]["version"]
    if isinstance(version, str):
        return version
    raise ValueError("expected a version for the shoal package")


def tag_version(tag):
    if not STABLE_TAG.fullmatch(tag):
        raise ValueError("expected a stable vMAJOR.MINOR.PATCH tag")
    return tag[1:]


def version_tag(version):
    version_parts(version)
    return f"v{version}"


def commit_id(revision):
    if not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", revision):
        raise ValueError("expected a full Git commit ID")
    return revision


def verified_tag_commit(refs, tag, revision):
    """Verify ls-remote output against a commit; return None for an absent tag.

    Prefer the peeled target of an annotated tag over its tag object. Callers
    own remote access and decide whether and how to retry a missing tag.
    """
    tag_version(tag)
    commit_id(revision)
    targets = dict(line.split()[::-1] for line in refs.splitlines())
    ref = f"refs/tags/{tag}"
    found = targets.get(ref + "^{}", targets.get(ref))
    if found is not None:
        commit_id(found)
        if found != revision:
            raise ValueError(f"tag {tag} points at {found}, not the released {revision}")
    return found


def pull_branch(pr, repository, number):
    """Recover a deleted branch label only for this repository's exact PR."""
    head = pr.get("head", {})
    branch = head.get("ref", "")
    if (number > 0 and pr.get("number") == number
            and branch == f"refs/pull/{number}/head"
            and pr.get("base", {}).get("repo", {}).get("full_name") == repository
            and head.get("repo", {}).get("full_name") == repository):
        return head.get("label", "")
    return branch


def release_targets():
    """Each release target's row: the Rust target, the asset platform, and the
    Homebrew OS and architecture selectors."""
    return [tuple(line.split()) for line in TARGETS_FILE.read_text().splitlines()]


# The binaries a release builds for each target and attaches bare.
BINARIES = ("shoal", "quay")


def binary_asset(version, platform, binary="shoal"):
    """A bare binary of a platform. `shoal update` of a downloaded binary
    reads shoal's."""
    return f"{binary}-v{version}-{platform}"


def app_archive(version, platform):
    """The archive holding a macOS platform's Shoal.app."""
    return f"shoal-v{version}-{platform}-app.tar.gz"


def release_assets(version):
    """Every asset a release publishes besides its checksums."""
    binaries = {binary_asset(version, platform, binary)
                for binary in BINARIES for _, platform, _, _ in release_targets()}
    apps = {app_archive(version, platform)
            for _, platform, platform_os, _ in release_targets() if platform_os == "macos"}
    return binaries | apps
