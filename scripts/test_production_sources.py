from pathlib import Path
import tempfile
import unittest

from production_sources import production_texts, test_texts


class ProductionTextsTests(unittest.TestCase):
    def test_test_modules_and_test_files_are_left_out(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            item = 'const A: &str = "kept";\n'

            def write(path, text):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text)

            write("crates/jobs/src/lib.rs",
                  "#[cfg(test)]\nmod tests;\n#[cfg(any(test, feature = \"test-support\"))]\n"
                  "pub mod fake;\n#[cfg(test)]\nmod inline {\n    " + item + "}\n" + item)
            for path in ("crates/jobs/src/tests.rs", "crates/jobs/src/fake.rs",
                         "crates/jobs/src/fake/rows.rs", "crates/jobs/src/stand_in/rows.rs",
                         "crates/jobs/tests/rows.rs", "crates/jobs/src/store.rs"):
                write(path, item)
            texts = production_texts(root, ["crates/jobs/"])
            self.assertEqual(sorted(texts), ["crates/jobs/src/lib.rs", "crates/jobs/src/store.rs"])
            self.assertEqual(texts["crates/jobs/src/lib.rs"].count("kept"), 1)

    def test_test_texts_keep_only_test_code(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)

            def write(path, text):
                (root / path).parent.mkdir(parents=True, exist_ok=True)
                (root / path).write_text(text)

            write("crates/jobs/src/lib.rs",
                  "#[cfg(test)]\nmod tests;\nconst A: u8 = 1;\n"
                  "#[cfg(test)]\nmod inline {\n    const B: u8 = 2;\n}\n")
            write("crates/jobs/src/tests.rs", "const C: u8 = 3;\n")
            write("crates/jobs/src/store.rs", "const D: u8 = 4;\n")
            texts = test_texts(root, ["crates/jobs/"])
            self.assertEqual(sorted(texts), ["crates/jobs/src/lib.rs", "crates/jobs/src/tests.rs"])
            self.assertNotIn("const A", texts["crates/jobs/src/lib.rs"])
            self.assertIn("const B: u8 = 2;", texts["crates/jobs/src/lib.rs"])
            self.assertEqual(texts["crates/jobs/src/lib.rs"].count("\n"), 7)


if __name__ == "__main__":
    unittest.main()
