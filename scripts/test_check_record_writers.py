from pathlib import Path
import tempfile
import unittest

import check_record_writers as check

DIRECTORIES = {"shoal-store": ("crates/shoal-store/",), "jobs": ("crates/jobs/",),
               "notes": ("crates/notes/",)}
WRITERS = {"JobWriter": "jobs"}


class CheckRecordWritersTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.write("crates/shoal-store/src/jobs.rs",
                   "// writer = pub CommentWriter;\nstored_record! {\n"
                   "    pub JobKind(Job) kind jobs { }\n    schema = crate::CORE;\n"
                   "    writer = pub JobWriter;\n    samples = vec![];\n}\n")

    def write(self, path, text):
        path = self.root / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def found(self, writers=WRITERS):
        return [(problem.path, problem.line, problem.writer)
                for problem in check.problems(self.root, DIRECTORIES, writers)]

    def test_a_public_writer_made_outside_its_owner_and_the_seeds_is_refused(self):
        make = "fn f() {\n    tx.put(&JobWriter::new(), job);\n}\n"
        for path in ("crates/jobs/src/store.rs", "crates/jobs/src/store/tests.rs",
                     "crates/shoal-store/src/test_support/seeds.rs",
                     "crates/notes/src/store.rs", "crates/notes/src/store/tests.rs",
                     "crates/shoal-store/src/jobs/tests.rs"):
            self.write(path, make)
        self.write("crates/notes/src/comments.rs", "// JobWriter::new()\n")
        self.assertEqual(self.found(), [("crates/notes/src/store.rs", 2, "JobWriter"),
                                        ("crates/notes/src/store/tests.rs", 2, "JobWriter"),
                                        ("crates/shoal-store/src/jobs/tests.rs", 2,
                                         "JobWriter")])

    def test_an_unlisted_public_writer_and_a_stale_or_unowned_entry_are_refused(self):
        writers = {"GoneWriter": "jobs", "JobWriter": "unknown"}
        self.assertEqual(self.found(writers), [(check.LISTING, 0, "GoneWriter"),
                                               (check.LISTING, 0, "JobWriter")])
        self.assertEqual(self.found({}), [("crates/shoal-store/src/jobs.rs", 5, "JobWriter")])


if __name__ == "__main__":
    unittest.main()
