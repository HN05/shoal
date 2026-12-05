"""The macOS app archive depends only on the app's files and the given time."""

import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / ".forgejo" / "scripts" / "archive-app.py"


class ArchiveAppTests(unittest.TestCase):
    def archive(self, root, name, file_mtime):
        app = root / "Shoal.app"
        for path, text in (("Contents/Info.plist", "plist"), ("Contents/MacOS/shoal", "binary"),
                           ("Contents/_CodeSignature/CodeResources", "signature")):
            (app / path).parent.mkdir(parents=True, exist_ok=True)
            (app / path).write_text(text)
            os.utime(app / path, (file_mtime, file_mtime))
        (app / "Contents/MacOS/shoal").chmod(0o755)
        output = root / name
        subprocess.run([sys.executable, str(SCRIPT), str(app), str(output), "1700000000"],
                       check=True)
        return output

    def test_the_archive_depends_only_on_the_files_and_the_given_time(self):
        with tempfile.TemporaryDirectory() as first, tempfile.TemporaryDirectory() as second:
            one = self.archive(Path(first), "one.tar.gz", 1)
            other = self.archive(Path(second), "other.tar.gz", 2)
            self.assertEqual(one.read_bytes(), other.read_bytes())
            # The gzip header's MTIME field.
            self.assertEqual(one.read_bytes()[4:8], bytes(4))
            with tarfile.open(one) as archive:
                members = archive.getmembers()
                self.assertEqual([member.name for member in members], [
                    "Shoal.app", "Shoal.app/Contents", "Shoal.app/Contents/Info.plist",
                    "Shoal.app/Contents/MacOS", "Shoal.app/Contents/MacOS/shoal",
                    "Shoal.app/Contents/_CodeSignature", "Shoal.app/Contents/_CodeSignature/CodeResources",
                ])
                self.assertEqual({(member.mtime, member.uid, member.gid, member.uname, member.gname)
                                  for member in members}, {(1700000000, 0, 0, "", "")})
                self.assertEqual(archive.getmember("Shoal.app/Contents/MacOS/shoal").mode & 0o111, 0o111)
                self.assertEqual(archive.extractfile("Shoal.app/Contents/MacOS/shoal").read(), b"binary")


if __name__ == "__main__":
    unittest.main()
