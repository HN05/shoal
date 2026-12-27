from pathlib import Path
import tempfile
import unittest

from check_doctests import skipped_doctests

DOCTEST = "/// ```\n/// f();\n/// ```\npub fn f() {}\n"


class SkippedDoctestsTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def skipped(self, source, doctest, kind="lib"):
        path = self.root / "crates/ids/src/numbers.rs"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(source)
        target = {"kind": [kind], "doctest": doctest, "src_path": str(path.with_name("lib.rs"))}
        return skipped_doctests({"workspace_root": str(self.root), "workspace_members": ["ids"],
                                 "packages": [{"name": "ids", "id": "ids", "targets": [target]}]})

    def test_a_doc_test_in_a_library_that_turns_them_off_is_found(self):
        for kind in ("lib", "proc-macro"):
            with self.subTest(kind=kind):
                self.assertEqual(self.skipped(DOCTEST, doctest=False, kind=kind),
                                 [("ids", "crates/ids/src/numbers.rs")])

    def test_a_library_that_runs_its_doc_tests_or_has_none_passes(self):
        self.assertEqual(self.skipped(DOCTEST, doctest=True), [])
        self.assertEqual(self.skipped("/// Text.\npub fn f() {}\n", doctest=False), [])

    def test_a_binary_whose_code_rustdoc_never_tests_passes(self):
        self.assertEqual(self.skipped(DOCTEST, doctest=False, kind="bin"), [])


if __name__ == "__main__":
    unittest.main()
