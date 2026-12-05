"""The target directory slot lock keeps concurrent shells in separate slots, with or
without flock(1), and frees a slot when its shell exits."""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / ".forgejo" / "scripts" / "lock-target-dir.sh"
BASH = shutil.which("bash")


class LockTargetDirTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.bin = self.root / "bin"
        self.bin.mkdir()
        # The script checks that cargo takes content fingerprints; this one does.
        cargo = self.bin / "cargo"
        cargo.write_text("#!/bin/sh\nexit 0\n")
        cargo.chmod(0o755)

    def tools(self, *names):
        """Give the shells only these tools besides cargo, as on a Mac without flock."""
        for name in names:
            (self.bin / name).symlink_to(shutil.which(name) if name != "python3" else sys.executable)

    def shell(self):
        """A shell that takes a slot, prints it, and holds it until its stdin closes."""
        env = {"PATH": str(self.bin), "CARGO_TARGET_DIR": str(self.root / "target"), "HOME": str(self.root)}
        return subprocess.Popen(
            [BASH, "-c", f'. "{SCRIPT}" >/dev/null; printf "%s\\n" "$CARGO_TARGET_DIR"; read -r _ || true'],
            cwd=self.root, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)

    def slot(self, shell):
        return Path(shell.stdout.readline().strip()).name

    def release(self, shell):
        shell.stdin.close()
        self.assertEqual(shell.wait(timeout=60), 0)
        shell.stdout.close()

    def assert_slots_apart_and_freed(self):
        first = self.shell()
        self.assertEqual(self.slot(first), "slot-0")
        second = self.shell()
        self.assertEqual(self.slot(second), "slot-1")
        self.release(first)
        third = self.shell()
        self.assertEqual(self.slot(third), "slot-0")
        self.release(second)
        self.release(third)

    def test_without_flock_python_keeps_slots_apart(self):
        self.tools("mkdir", "python3")
        self.assert_slots_apart_and_freed()

    @unittest.skipUnless(shutil.which("flock"), "flock(1) is not installed")
    def test_with_flock_slots_stay_apart(self):
        self.tools("mkdir", "flock")
        self.assert_slots_apart_and_freed()


if __name__ == "__main__":
    unittest.main()
