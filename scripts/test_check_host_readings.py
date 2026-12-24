from pathlib import Path
import tempfile
import unittest

import check_host_readings as check

LOAD = "crates/core/src/load.rs"


class CheckHostReadingsTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def write(self, path, text):
        path = self.root / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def found(self, listing=None):
        return [(problem.path, problem.line, problem.reason) for problem in
                check.problems(self.root, ["crates/core/"], listing or {})]

    def test_an_unlisted_path_or_interface_is_refused_with_its_line(self):
        self.write(LOAD, 'fn load() {\n    read("/proc/loadavg");\n    rustix::fs::statvfs(path);\n'
                         '    sysctl::read(c"hw.memsize");\n}\n')
        self.assertEqual(self.found(), [
            (LOAD, 2, "reads the machine through `/proc/loadavg`"),
            (LOAD, 3, "reads the machine through `statvfs`"),
            (LOAD, 4, "reads the machine through `sysctl`"),
        ])

    def test_a_listed_reading_admits_no_other_in_its_file(self):
        self.write(LOAD, 'fn load() { read("/proc/loadavg"); read("/proc/meminfo"); }\n')
        listing = {"readings": {f"{LOAD} /proc/meminfo": "ample memory"}}
        self.assertEqual(self.found(listing),
                         [(LOAD, 1, "reads the machine through `/proc/loadavg`")])

    def test_a_root_joined_with_a_path_is_refused(self):
        self.write(LOAD, 'fn load() {\n    read(Path::new("/proc").join("loadavg"));\n'
                         '    read(Path::new("/sys/").join("class"));\n}\n')
        self.assertEqual(self.found(), [
            (LOAD, 2, "reads the machine through `/proc`"),
            (LOAD, 3, "reads the machine through `/sys`"),
        ])

    def test_process_records_comments_and_tests_pass(self):
        self.write(LOAD, '// Unlike /proc/loadavg or statvfs().\n'
                         'fn own() { read("/proc/self/stat"); read(format!("/proc/{pid}/stat")); }\n'
                         '#[cfg(test)]\nmod tests;\n')
        self.write("crates/core/src/load/tests.rs", 'fn f() { read("/proc/loadavg"); }\n')
        self.assertEqual(self.found(), [])

    def test_stale_empty_and_misplaced_entries_fail(self):
        self.write(LOAD, 'fn load() { read("/proc/loadavg"); }\n')
        listing = {"readings": {f"{LOAD} /proc/loadavg": " ", f"{LOAD} statvfs": "ample space"},
                   "pending": {}}
        self.assertEqual([(path, reason.split(":")[0]) for path, _, reason in self.found(listing)], [
            (check.LISTING, "[pending] is no table of the listing"),
            (check.LISTING, f"`{LOAD} /proc/loadavg` says nothing"),
            (check.LISTING, f"`{LOAD} statvfs` is listed, but the file reads no such thing"),
        ])


if __name__ == "__main__":
    unittest.main()
