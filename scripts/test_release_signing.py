import base64
from contextlib import redirect_stdout
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import release_signing as signing
from release_metadata import trusted_keys

FIXTURES = Path(__file__).parents[1] / "crates/shoal-release/src/tests/fixtures"
TAG = "v1.2.3"


def private_key(algorithm="ed25519"):
    return subprocess.check_output(["openssl", "genpkey", "-algorithm", algorithm],
                                   text=True, stderr=subprocess.DEVNULL)


class ReleaseSigningTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        for _, _, asset in signing.signed_executables(TAG):
            (self.root / asset).write_text(f"binary {asset}")
        self.manifest = self.root / "manifest"
        self.manifest.write_text(signing.manifest(TAG, self.root))

    def verifies(self, key, line):
        """Whether OpenSSL accepts a signature line for the manifest."""
        signature = self.root / "signature"
        signature.write_bytes(base64.b64decode(line.split()[1]))
        public = self.root / "public"
        public.write_bytes(signing.PUBLIC_KEY_PREFIX + base64.b64decode(signing.public_key(key)))
        return subprocess.run(
            ["openssl", "pkeyutl", "-verify", "-rawin", "-pubin", "-keyform", "DER",
             "-inkey", str(public), "-sigfile", str(signature), "-in", str(self.manifest)],
            capture_output=True, check=False).returncode == 0

    def test_the_manifest_describes_both_components_for_every_linux_target(self):
        document = json.loads(self.manifest.read_text())
        self.assertEqual((document["format"], document["version"]), (1, "1.2.3"))
        self.assertEqual(
            [(artifact["component"], artifact["target"], artifact["asset"])
             for artifact in document["artifacts"]],
            [("shoal", "aarch64-unknown-linux-musl", "shoal-v1.2.3-linux-arm64"),
             ("shoal", "x86_64-unknown-linux-musl", "shoal-v1.2.3-linux-x86_64"),
             ("shoal-privileged", "aarch64-unknown-linux-musl", "shoal-privileged-v1.2.3-linux-arm64"),
             ("shoal-privileged", "x86_64-unknown-linux-musl", "shoal-privileged-v1.2.3-linux-x86_64")])

    def test_the_verifiers_fixture_is_what_the_script_writes(self):
        # crates/shoal-release verifies this manifest with the fixture's
        # signature. After changing the manifest, sign the fixture again with a
        # new key.
        self.assertEqual((FIXTURES / "release-manifest.json").read_text(), self.manifest.read_text())

    def test_a_retired_key_signs_beside_the_one_the_release_trusts(self):
        retired, current = private_key(), private_key()
        trusted = {"current": signing.public_key(current)}
        lines = signing.sign(TAG, self.manifest, retired + current, trusted).splitlines()
        self.assertEqual([line.split()[0] for line in lines],
                         [signing.public_key(retired), signing.public_key(current)])
        self.assertTrue(self.verifies(retired, lines[0]))
        self.assertTrue(self.verifies(current, lines[1]))
        self.assertFalse(self.verifies(current, lines[0]))

    def test_refuses_to_sign_without_a_key_the_release_trusts(self):
        key = private_key()
        for case, keys, trusted in [("no key", "", {"test": signing.public_key(key)}),
                                    ("an untrusted key", key, {"other": "AAAA"}),
                                    ("no trusted key", key, {})]:
            with self.subTest(case), self.assertRaisesRegex(ValueError, "no key that v1.2.3 trusts"):
                signing.sign(TAG, self.manifest, keys, trusted)

    def test_refuses_a_key_of_another_algorithm(self):
        with self.assertRaisesRegex(ValueError, "not an Ed25519 key"):
            signing.public_key(private_key("x25519"))

    def test_refuses_a_manifest_of_anything_but_the_release(self):
        key = private_key()
        trusted = {"test": signing.public_key(key)}
        document = json.loads(self.manifest.read_text())
        artifacts = document["artifacts"]
        swapped = [dict(artifacts[0], target=artifacts[1]["target"]), *artifacts[1:]]
        for case, change in [("another version", {"version": "1.2.4"}),
                             ("another format", {"format": 2}),
                             ("a missing executable", {"artifacts": artifacts[1:]}),
                             ("an added executable", {"artifacts": artifacts + artifacts[:1]}),
                             ("a swapped target", {"artifacts": swapped})]:
            with self.subTest(case):
                self.manifest.write_text(json.dumps({**document, **change}))
                with self.assertRaisesRegex(ValueError, "does not describe the executables of v1.2.3"):
                    signing.sign(TAG, self.manifest, key, trusted)

    def test_the_commands_print_the_manifest_and_its_signatures(self):
        key = private_key()

        def run(*arguments):
            with patch.object(sys, "argv", ["release_signing.py", *map(str, arguments)]), \
                    patch.dict(os.environ, {"RELEASE_SIGNING_KEYS": key}), \
                    patch.object(signing, "trusted_keys", return_value={"test": signing.public_key(key)}), \
                    redirect_stdout(io.StringIO()) as output:
                signing.main()
                self.assertNotIn("RELEASE_SIGNING_KEYS", os.environ)
            return output.getvalue()

        self.assertEqual(run("manifest", TAG, self.root), self.manifest.read_text())
        self.assertTrue(self.verifies(key, run("sign", TAG, self.manifest)))

    def test_the_committed_trusted_keys_are_ed25519_keys(self):
        for name, key in trusted_keys().items():
            with self.subTest(name):
                self.assertEqual(len(base64.b64decode(key, validate=True)), 32)


if __name__ == "__main__":
    unittest.main()
