#!/usr/bin/env python3
"""Describe a release's Linux executables and sign the description.

`manifest <tag> <directory>` prints the manifest of the executables the
directory holds. `sign <tag> <manifest>` prints its signatures by the keys in
RELEASE_SIGNING_KEYS, one or more Ed25519 private keys in PEM. They are separate
so that the job holding the keys needs no build output but the manifest.
crates/shoal-release verifies both.
"""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess

from release_metadata import binary_asset, release_targets, tag_version as version, trusted_keys

# Installed verifiers refuse another format (crates/shoal-release/src/manifest.rs).
FORMAT = 1
COMPONENTS = ("shoal", "shoal-privileged")
PRIVATE_KEY = re.compile(r"-----BEGIN PRIVATE KEY-----.+?-----END PRIVATE KEY-----\n?", re.S)
# What precedes an Ed25519 public key in its DER encoding (RFC 8410).
PUBLIC_KEY_PREFIX = bytes.fromhex("302a300506032b6570032100")


def signed_executables(tag):
    return [(component, target, binary_asset(version(tag), platform, component))
            for component in COMPONENTS
            for target, platform, platform_os, _ in release_targets() if platform_os == "linux"]


def manifest(tag, directory):
    artifacts = []
    for component, target, asset in signed_executables(tag):
        data = (directory / asset).read_bytes()
        artifacts.append({"component": component, "target": target, "asset": asset,
                          "size": len(data), "sha256": hashlib.sha256(data).hexdigest()})
    document = {"format": FORMAT, "version": version(tag), "artifacts": artifacts}
    return json.dumps(document, indent=2) + "\n"


def check_manifest(tag, text):
    """Refuse a manifest of anything but exactly this release's executables."""
    document = json.loads(text)
    described = [(artifact["component"], artifact["target"], artifact["asset"])
                 for artifact in document["artifacts"]]
    if (document["format"], document["version"]) != (FORMAT, version(tag)) \
            or described != signed_executables(tag):
        raise ValueError(f"the manifest does not describe the executables of {tag}")


def openssl(*arguments, key):
    return subprocess.run(["openssl", *arguments], input=key.encode(), stdout=subprocess.PIPE,
                          check=True).stdout


def public_key(key):
    encoded = openssl("pkey", "-pubout", "-outform", "DER", key=key)
    if not encoded.startswith(PUBLIC_KEY_PREFIX):
        raise ValueError("a signing key is not an Ed25519 key")
    return base64.b64encode(encoded.removeprefix(PUBLIC_KEY_PREFIX)).decode()


def sign(tag, path, private_keys, trusted):
    """The signature by each private key, after its public key. A key that the
    release's build no longer trusts signs too, for the installed builds that do."""
    check_manifest(tag, path.read_text())
    signatures = {}
    for key in PRIVATE_KEY.findall(private_keys):
        signature = openssl("pkeyutl", "-sign", "-rawin", "-inkey", "/dev/stdin", "-in", str(path),
                            key=key)
        signatures[public_key(key)] = base64.b64encode(signature).decode()
    if signatures.keys().isdisjoint(trusted.values()):
        raise ValueError(f"RELEASE_SIGNING_KEYS holds no key that {tag} trusts")
    return "".join(f"{public} {signature}\n" for public, signature in signatures.items())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    command = commands.add_parser("manifest")
    command.add_argument("tag")
    command.add_argument("directory", type=Path)
    command = commands.add_parser("sign")
    command.add_argument("tag")
    command.add_argument("manifest", type=Path)
    args = parser.parse_args()
    # Popped, so no subprocess inherits the keys.
    private_keys = os.environ.pop("RELEASE_SIGNING_KEYS", "")
    try:
        if args.command == "manifest":
            print(manifest(args.tag, args.directory), end="")
        else:
            print(sign(args.tag, args.manifest, private_keys, trusted_keys()), end="")
    except (ValueError, KeyError, OSError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Signing the release failed: {error}\n")


if __name__ == "__main__":
    main()
