#!/usr/bin/env python3
"""Attach release binaries to the Forgejo release and mirror it to GitHub.

`forgejo <tag> <files...>` uploads one platform's files to the existing Forgejo
release for the tag. `checksums <tag>` attaches SHA256SUMS there once every
asset of the release is attached. `github <tag> <files...>` waits for the push
mirror to carry the tag, creates the GitHub release when missing, synchronizes
its adapted notes, and uploads the files.

SHA256SUMS goes last and marks a complete asset set: assets on a release that
has it are left alone. Until then, an upload replaces each asset of its name
that an earlier build attached, so a rerun never mixes one platform's files
from two builds.

The macOS release job runs this with macOS's own Python 3.9.
"""
import argparse
import hashlib
import json
import mimetypes
import os
from pathlib import Path
import subprocess
import time
import uuid
from urllib.error import HTTPError
from urllib.request import Request, urlopen

import release_notes
from release_metadata import (commit_id, http_error_message, release_assets, tag_version as version,
                               verified_tag_commit)

GITHUB_API = "https://api.github.com"
GITHUB_UPLOADS = "https://uploads.github.com"
MANIFEST = "SHA256SUMS"


def request(url, token, scheme, data=None, content_type="application/json", method=None):
    body = json.dumps(data).encode() if isinstance(data, dict) else data
    headers = {"Authorization": f"{scheme} {token}", "Accept": "application/json"}
    if body is not None:
        headers["Content-Type"] = content_type
    with urlopen(Request(url, data=body, headers=headers, method=method), timeout=300) as response:
        payload = response.read()
        return json.loads(payload) if payload else None


def multipart(path):
    """One `attachment` file part, as Forgejo's asset endpoint expects."""
    boundary = uuid.uuid4().hex
    head = (f"--{boundary}\r\nContent-Disposition: form-data; name=\"attachment\"; "
            f"filename=\"{path.name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").encode()
    return head + path.read_bytes() + f"\r\n--{boundary}--\r\n".encode(), \
        f"multipart/form-data; boundary={boundary}"


def plan(files, existing):
    """Files to upload, manifest last, and ids of the attached assets they replace.

    A release with the manifest attached is complete and nothing is touched.
    Otherwise an attached asset of an upload's name is what an earlier build
    left, and the upload replaces it."""
    attached = {asset["name"]: asset["id"] for asset in existing}
    if MANIFEST in attached:
        print(f"{MANIFEST} already attached; leaving the complete asset set unchanged")
        return [], []
    uploads = sorted(files, key=lambda path: (path.name == MANIFEST, path.name))
    return uploads, [attached[path.name] for path in uploads if path.name in attached]


def forgejo_release(tag):
    """The Forgejo API's base URL for the repository, its token and the tag's release."""
    base = os.environ["RELEASE_API_URL"].rstrip("/") + "/repos/" + os.environ["RELEASE_REPOSITORY"]
    token = os.environ["RELEASE_AUTOMATION_TOKEN"]
    return base, token, request(f"{base}/releases/tags/{tag}", token, "token")


def forgejo(tag, files):
    base, token, release = forgejo_release(tag)
    uploads, stale = plan(files, release["assets"])
    for asset_id in stale:
        request(f"{base}/releases/{release['id']}/assets/{asset_id}", token, "token", method="DELETE")
        print(f"asset {asset_id}: removed partial upload from an earlier build")
    for path in uploads:
        body, content_type = multipart(path)
        request(f"{base}/releases/{release['id']}/assets?name={path.name}", token, "token",
                body, content_type)
        print(f"{path.name}: attached to Forgejo release {tag}")


def sha256(url, token):
    digest = hashlib.sha256()
    headers = {"Authorization": f"token {token}"}
    with urlopen(Request(url, headers=headers), timeout=300) as response:
        while chunk := response.read(1 << 20):
            digest.update(chunk)
    return digest.hexdigest()


def checksums(tag, directory):
    """Attach the manifest of the Forgejo release's assets, written to *directory*,
    once the platform jobs have attached every one."""
    _, token, release = forgejo_release(tag)
    attached = {asset["name"]: asset for asset in release["assets"]}
    if MANIFEST in attached:
        print(f"{MANIFEST} already attached; leaving the complete asset set unchanged")
        return
    expected = release_assets(version(tag))
    missing, unexpected = sorted(expected - attached.keys()), sorted(attached.keys() - expected)
    if missing:
        raise ValueError(f"the release lacks {', '.join(missing)}; rerun the job that builds it")
    if unexpected:
        raise ValueError(f"the release has assets it does not publish: {', '.join(unexpected)}; "
                         "delete them and rerun")
    lines = [f"{sha256(asset['browser_download_url'], token)}  {name}"
             for name, asset in sorted(attached.items())]
    manifest = directory / MANIFEST
    manifest.write_text("\n".join(lines) + "\n")
    forgejo(tag, [manifest])


def mirrored(repository, tag, revision, attempts=30, delay=20):
    """Wait until GitHub's copy of the tag points at the released commit."""
    for attempt in range(attempts):
        refs = subprocess.check_output(
            ["git", "ls-remote", f"https://github.com/{repository}.git",
             f"refs/tags/{tag}", f"refs/tags/{tag}^{{}}"], text=True)
        if verified_tag_commit(refs, tag, revision) is not None:
            return
        if attempt + 1 < attempts:
            print(f"waiting for the GitHub mirror to receive {tag}")
            time.sleep(delay)
    raise ValueError(f"GitHub mirror never received {tag}; check the push mirror and rerun")


def github(tag, files, revision):
    repository = os.environ["RELEASE_REPOSITORY"]
    token = os.environ["RELEASE_TOKEN_GITHUB"]
    mirrored(repository, tag, revision)
    base = f"{GITHUB_API}/repos/{repository}/releases"
    source_api = os.environ["RELEASE_API_URL"].rstrip("/")
    source = request(f"{source_api}/repos/{repository}/releases/tags/{tag}",
                     os.environ["RELEASE_AUTOMATION_TOKEN"], "token")
    body = release_notes.for_github(
        source["body"], source_api.removesuffix("/api/v1") + f"/{repository}", repository)
    try:
        release = request(f"{base}/tags/{tag}", token, "Bearer")
    except HTTPError as error:
        if error.code != 404:
            raise
        error.close()
        release = request(base, token, "Bearer", {
            "tag_name": tag, "name": f"Shoal {version(tag)}", "draft": False, "prerelease": False,
            "body": body,
        })
        print(f"created GitHub release {tag}")
    if release.get("draft") or release["tag_name"] != tag:
        raise ValueError(f"unexpected GitHub release for {tag}")
    if release.get("body") != body:
        request(f"{base}/{release['id']}", token, "Bearer", {"body": body}, method="PATCH")
    uploads, stale = plan(files, release["assets"])
    for asset_id in stale:
        request(f"{GITHUB_API}/repos/{repository}/releases/assets/{asset_id}", token, "Bearer",
                method="DELETE")
        print(f"asset {asset_id}: removed partial upload from an earlier build")
    for path in uploads:
        content_type = mimetypes.guess_type(path.name)[0] or "application/octet-stream"
        request(f"{GITHUB_UPLOADS}/repos/{repository}/releases/{release['id']}/assets?name={path.name}",
                token, "Bearer", path.read_bytes(), content_type)
        print(f"{path.name}: attached to GitHub release {tag}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("forgejo", "github"):
        command = commands.add_parser(name)
        command.add_argument("tag")
        command.add_argument("files", nargs="+", type=Path)
    commands.choices["github"].add_argument("--revision", help="released commit the GitHub tag must match")
    command = commands.add_parser("checksums")
    command.add_argument("tag")
    command.add_argument("--directory", type=Path, default=Path.cwd(),
                         help="where to write the manifest before attaching it")
    args = parser.parse_args()
    try:
        version(args.tag)
        for path in getattr(args, "files", []):
            if not path.is_file():
                raise ValueError(f"{path} is not a file")
        if args.command == "forgejo":
            forgejo(args.tag, args.files)
        elif args.command == "checksums":
            checksums(args.tag, args.directory)
        else:
            commit_id(args.revision or "")
            github(args.tag, args.files, args.revision)
    except HTTPError as error:
        parser.exit(1, f"Publishing assets failed: {http_error_message(error)}\n")
    except (ValueError, KeyError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Publishing assets failed: {error}\n")


if __name__ == "__main__":
    main()
