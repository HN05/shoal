from pathlib import Path
import tempfile
import unittest

import check_assert_messages as check


class CheckAssertMessagesTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def write(self, path, text):
        path = self.root / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def found(self, directories=("crates/core/",)):
        return [(problem.path, problem.line) for problem in check.problems(self.root, directories)]

    def test_an_assert_over_contains_without_a_message_is_refused_with_its_file_and_line(self):
        self.write("crates/core/src/tests.rs",
                   'fn f() {\n    let error = run();\n    assert!(error.contains("missing"));\n}\n')
        self.assertEqual(self.found(), [("crates/core/src/tests.rs", 3)])

    def test_an_assert_with_a_message_passes(self):
        self.write("crates/core/src/tests.rs",
                   'assert!(error.contains("missing"), "{error}");\n'
                   'assert!(output.status.success() && out.contains("x"), "{}", printed(&output));\n'
                   'assert!(error.contains("a"), r#"{error}"#);\n')
        self.assertEqual(self.found(), [])

    def test_an_assert_that_calls_no_contains_needs_no_message(self):
        self.write("crates/core/src/tests.rs",
                   "assert!(ready);\nassert!(items.is_empty());\nassert_eq!(a.contains(b), true);\n"
                   "debug_assert!(names.contains(&name));\n")
        self.assertEqual(self.found(), [])

    def test_a_contains_anywhere_in_the_condition_counts(self):
        self.write("crates/core/tests/run.rs",
                   "assert!(\n    alerts\n        .iter()\n"
                   '        .any(|alert| alert.contains("done"))\n);\n'
                   "assert!(!(1..=3).contains(&n) || other);\n"
                   "assert!{names . contains(&n)};\n")
        self.assertEqual(self.found(), [("crates/core/tests/run.rs", 1),
                                        ("crates/core/tests/run.rs", 6),
                                        ("crates/core/tests/run.rs", 7)])

    def test_a_comma_inside_the_condition_is_no_message(self):
        self.write("crates/core/src/tests.rs",
                   'assert!(refusal(form, &["a.png"]).contains("image b.png"));\n'
                   'assert!(described(&["run", ""]).contains(&"2".into()));\n'
                   'assert!(format!("{}, {}", a, b).contains(", "));\n')
        self.assertEqual(self.found(), [("crates/core/src/tests.rs", 1),
                                        ("crates/core/src/tests.rs", 2),
                                        ("crates/core/src/tests.rs", 3)])

    def test_comments_and_strings_hold_no_assert(self):
        self.write("crates/core/src/lib.rs",
                   '// assert!(error.contains("missing"));\n'
                   '/* assert!(a.contains(b)); /* nested */ assert!(c.contains(d)); */\n'
                   'const DOC: &str = "assert!(error.contains(\\"x\\"))";\n'
                   'const RAW: &str = r#"assert!(error.contains("x"))"#;\n'
                   "const QUOTE: char = '\"';\n"
                   'fn f<\'a>(x: &\'a str) { assert!(x.contains(\'(\')); }\n')
        self.assertEqual(self.found(), [("crates/core/src/lib.rs", 6)])

    def test_only_a_package_s_src_and_tests_are_read(self):
        self.write("crates/core/benches/b.rs", 'assert!(a.contains("b"));\n')
        self.write("crates/core/src/notes.txt", 'assert!(a.contains("b"));\n')
        self.write("src/main.rs", 'assert!(a.contains("b"));\n')
        self.assertEqual(self.found(), [])
        self.assertEqual(self.found(("src/",)), [("src/main.rs", 1)])


if __name__ == "__main__":
    unittest.main()
