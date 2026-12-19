import os
from pathlib import Path
import re
import subprocess
import tempfile
import unittest


from release_metadata import BINARIES

SCRIPTS = Path(__file__).resolve().parents[1] / ".forgejo" / "scripts"
WORKFLOWS = SCRIPTS.parent / "workflows"


def release_targets():
    return [line.split() for line in (SCRIPTS / "release-targets.txt").read_text().splitlines()]


def executable(path, body):
    path.write_text(f"#!/bin/sh\n{body}\n")
    path.chmod(0o755)


def build_loops(workflow):
    """Each target loop of *workflow*, with the platform it filters the targets by."""
    text = (WORKFLOWS / workflow).read_text()
    loops = re.findall(r"          while read.*?\n          done[^\n]*", text, re.S)
    return [(re.search(r'\[ "\$os" = (\w+) \]', loop)[1], loop) for loop in loops]


class BuildLoopTests(unittest.TestCase):
    def run_loop(self, loop):
        """Run a workflow's loop with stand-in helpers; return its output and the files it put in dist."""
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            source = root / "source"
            (source / "dist").mkdir(parents=True)
            script_dir = source / ".forgejo/scripts"
            script_dir.mkdir(parents=True)
            for directory in (root, root / ".forgejo/scripts", script_dir):
                directory.mkdir(parents=True, exist_ok=True)
                (directory / "release-targets.txt").write_bytes((SCRIPTS / "release-targets.txt").read_bytes())
                # A helper that reads stdin must not consume the loop's target rows.
                executable(directory / "build-release.sh", 'read -r ignored || true\nprintf "%s\\n" "$1"')
            executable(root / "sign-macos.sh", 'printf "signed %s %s into %s with %s\\n" "$2" "$3" "$4" "$1"')
            executable(root / "archive-app.py", 'printf "%s at %s\\n" "$1" "$3" > "$2"')
            result = subprocess.run(
                ["bash", "-eu", "-o", "pipefail", "-c", 'cp() { printf "%s\\n" "$1" > "$2"; };\n' + loop],
                cwd=source, input="build input\n", capture_output=True, text=True, check=True,
                env={**os.environ, "CARGO_TARGET_DIR": str(root / "target"),
                     "RELEASE_TAG": "v0.2.0", "epoch": "0", "pem": "key.pem"},
            )
            dist = {asset.name: asset.read_text() for asset in (source / "dist").iterdir()}
            return root, result.stdout.splitlines(), dist

    def test_each_loop_builds_only_its_platforms_targets(self):
        for workflow in ("release-build.yml", "release.yml"):
            loops = build_loops(workflow)
            self.assertEqual(sorted(platform_os for platform_os, _ in loops), ["linux", "macos"])
            for platform_os, loop in loops:
                with self.subTest(workflow=workflow, platform=platform_os):
                    root, output, _ = self.run_loop(loop)
                    expected = []
                    for target, _, target_os, _ in release_targets():
                        if target_os != platform_os:
                            continue
                        expected.append(target)
                        if workflow == "release.yml" and target_os == "macos":
                            release = f"{root}/target/{target}/release"
                            expected.append(
                                f"signed {release}/shoal 0.2.0 into {release}/app/Shoal.app with key.pem")
                    self.assertEqual(output, expected)

    def test_release_publishes_each_binary_bare_and_macos_shoal_app_archived(self):
        for platform_os, loop in build_loops("release.yml"):
            with self.subTest(platform=platform_os):
                root, _, dist = self.run_loop(loop)
                expected = {}
                for target, platform, target_os, _ in release_targets():
                    if target_os != platform_os:
                        continue
                    release = f"{root}/target/{target}/release"
                    # The cp stub writes its source into the asset, the archive stub its arguments.
                    for binary in BINARIES:
                        expected[f"{binary}-v0.2.0-{platform}"] = f"{release}/{binary}\n"
                    if target_os == "macos":
                        expected[f"shoal-v0.2.0-{platform}-app.tar.gz"] = f"{release}/app/Shoal.app at 0\n"
                self.assertEqual(dist, expected)


class BuildReleaseTests(unittest.TestCase):
    def build(self, target, system, table=None, rustflags=None, symbols=300, unstripped=()):
        """Run build-release.sh under a stand-in `uname`, `cargo` and `nm`; return its result.

        `nm` lists *symbols* symbols for each of the target's built binaries that is
        *unstripped*, 300 for its others, and fails for any other file.
        """
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            script = root / "build-release.sh"
            script.write_bytes((SCRIPTS / "build-release.sh").read_bytes())
            (root / "release-targets.txt").write_text(
                table or (SCRIPTS / "release-targets.txt").read_text())
            executable(root / "uname", f"echo {system}")
            executable(root / "cargo", 'printf "%s|%s\\n" "$*" "$RUSTFLAGS"')
            release = root / "target" / target / "release"
            cases = "".join(f'  "{release / binary}") seq {symbols if binary in unstripped else 300};;\n'
                            for binary in BINARIES)
            executable(root / "nm", f'case "$1" in\n{cases}  *) exit 1;;\nesac')
            env = {key: value for key, value in os.environ.items() if key != "RUSTFLAGS"}
            env["CARGO_TARGET_DIR"] = str(root / "target")
            env["PATH"] = f"{root}{os.pathsep}{env['PATH']}"
            if rustflags is not None:
                env["RUSTFLAGS"] = rustflags
            return subprocess.run(["bash", str(script), target], env=env,
                                  capture_output=True, text=True, check=False)

    def test_linux_targets_build_with_zig_on_linux_and_macos(self):
        for target, _, target_os, _ in release_targets():
            if target_os != "linux":
                continue
            for system in ("Linux", "Darwin"):
                with self.subTest(target=target, system=system):
                    result = self.build(target, system)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertEqual(result.stdout.splitlines(), [
                        f"clean --workspace --release --target {target}|",
                        f"zigbuild --locked --release --target {target}|",
                    ])

    def test_macos_targets_build_with_header_room_on_macos(self):
        headerpad = "-C link-arg=-Wl,-headerpad_max_install_names"
        for target, _, target_os, _ in release_targets():
            if target_os != "macos":
                continue
            for rustflags in (None, "-D warnings"):
                with self.subTest(target=target, rustflags=rustflags):
                    result = self.build(target, "Darwin", rustflags=rustflags)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    flags = headerpad if rustflags is None else f"{rustflags} {headerpad}"
                    self.assertEqual(result.stdout.splitlines(), [
                        f"clean --workspace --release --target {target}|{flags}",
                        f"build --locked --release --target {target}|{flags}",
                    ])

    def test_stripped_binaries_pass(self):
        result = self.build("aarch64-apple-darwin", "Darwin", symbols=10000, unstripped=BINARIES)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_an_unstripped_binary_fails_the_build(self):
        for target, _, target_os, _ in release_targets():
            system = "Darwin" if target_os == "macos" else "Linux"
            for binary in BINARIES:
                with self.subTest(target=target, binary=binary):
                    result = self.build(target, system, symbols=10001, unstripped=(binary,))
                    self.assertEqual(result.returncode, 1)
                    self.assertIn(f"release/{binary}, found 10001 symbols", result.stderr,
                                  result.stderr)

    def test_a_macos_target_builds_only_on_macos(self):
        for target, _, target_os, _ in release_targets():
            if target_os != "macos":
                continue
            with self.subTest(target=target):
                result = self.build(target, "Linux")
                self.assertEqual(result.returncode, 1)
                self.assertEqual(result.stderr, f"Build {target} on macos, not on Linux\n")
                self.assertEqual(result.stdout, "")

    def test_targets_follow_the_table_beside_the_helper(self):
        table = "custom-target custom-platform linux arm\n"
        result = self.build("custom-target", "Linux", table=table)
        self.assertEqual(result.returncode, 0, result.stderr)
        result = self.build("aarch64-unknown-linux-musl", "Linux", table=table)
        self.assertEqual(result.returncode, 1)
        self.assertEqual(result.stderr, "Unknown release target: aarch64-unknown-linux-musl\n")
        self.assertEqual(result.stdout, "")


if __name__ == "__main__":
    unittest.main()
