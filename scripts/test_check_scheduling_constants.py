import unittest

import check_scheduling_constants as check

PATH = "crates/shoal-schedule/src/feedback/growth.rs"


class CheckSchedulingConstantsTests(unittest.TestCase):
    def found(self, text, reasons=None):
        listing = {"constants": {f"{PATH} {name}": why for name, why in (reasons or {}).items()}}
        return [(problem.path, problem.line, problem.reason)
                for problem in check.problems({PATH: text}, listing)]

    def test_a_constant_needs_a_reason(self):
        text = "use std::time::Duration;\n\nconst WATCHED: Duration = Duration::from_secs(60);\n"
        [(path, line, reason)] = self.found(text)
        self.assertEqual((path, line), (PATH, 3))
        self.assertIn("`WATCHED` states no reason", reason)
        self.assertEqual(len(self.found(text, {"WATCHED": " "})), 1)
        self.assertEqual(self.found(text, {"WATCHED": "a safety limit"}), [])

    def test_a_number_outside_a_constant_is_refused_even_with_a_suffix(self):
        lines = [line for _, line, _ in self.found(
            "fn f(x: u64) -> u64 {\n    x * 2\n}\nfn g() -> f64 {\n    0.95\n}\n"
            "fn h() -> u64 { 4_096u64 }\n")]
        self.assertEqual(lines, [2, 5, 7])

    def test_exponents_and_other_bases_are_numbers(self):
        lines = [line for _, line, _ in self.found(
            "fn f() -> f64 {\n    1e9\n}\nfn g() -> u64 {\n    0x4000\n}\n"
            "fn h() -> u64 {\n    0b101_u64 + 0x1 + 1e0 as u64\n}\n")]
        self.assertEqual(lines, [2, 5, 8])

    def test_a_constant_array_is_one_constant(self):
        text = "const A: [u64; 2] = [1, 5];\nconst B: [u8; 9] = [7; 9];\n"
        self.assertEqual([line for _, line, _ in self.found(text)], [1, 2])
        self.assertEqual(self.found(text, {"A": "a unit", "B": "a bound"}), [])

    def test_nothing_one_names_comments_and_tests_pass(self):
        self.assertEqual(self.found(
            "// waits 60 seconds\nfn f(u64s: [u8; 1]) -> f64 { 0.0 + 1.0 }\n"
            "fn text() -> &'static str { \"99\" }\n"
            "#[cfg(test)]\nmod tests {\n    const GIB: u64 = 1 << 30;\n    fn t() { f(7) }\n}\n"),
            [])

    def test_a_listed_constant_the_code_lacks_is_refused(self):
        [(path, _, reason)] = self.found("fn f() {}\n", {"GONE": "a safety limit"})
        self.assertEqual(path, check.LISTING)
        self.assertIn("no such constant", reason)

    def test_the_repository_passes_and_is_read(self):
        root = check.Path(check.__file__).resolve().parent.parent
        texts = check.scheduling_texts(root)
        self.assertIn(check.ROOTS[0], texts)
        listing = check.tomllib.loads(check.ALLOWED.read_text())
        self.assertEqual(check.problems(texts, listing), [])


if __name__ == "__main__":
    unittest.main()
