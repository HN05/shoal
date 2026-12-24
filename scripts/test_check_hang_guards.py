from pathlib import Path
import tempfile
import unittest

import check_hang_guards as check

LISTING = f"scripts/{check.ALLOWED.name}"


class CheckHangGuardsTests(unittest.TestCase):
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
                check.problems(self.root, ["crates/jobs/"], listing or {})]

    def test_each_plain_limit_in_test_code_is_refused_with_its_function(self):
        self.write("crates/jobs/src/tests.rs",
                   "async fn reply() {\n"
                   "    tokio::time::timeout(LIMIT, read()).await.unwrap();\n}\n"
                   "fn line() {\n    lines.recv_timeout(LIMIT).unwrap();\n}\n"
                   "fn poll() {\n    while std::time::Instant::now() < deadline {}\n}\n"
                   "fn quick() {\n    assert!(started.elapsed() < LIMIT);\n}\n"
                   "async fn either() {\n    tokio::select! {\n"
                   "        () = tokio::time::sleep(LIMIT) => panic!(),\n    }\n}\n"
                   "fn late() {\n    if started.elapsed() > LIMIT {\n        return false;\n    }\n}\n"
                   "fn meet() {\n    let _ = arrived.wait_timeout_while(count, LIMIT, below);\n}\n"
                   "fn waited() {\n    assert!(started.elapsed() >= LIMIT);\n}\n")
        self.assertEqual(self.found(), [
            ("crates/jobs/src/tests.rs", 2, "`reply` limits a wait with `timeout`"),
            ("crates/jobs/src/tests.rs", 5, "`line` limits a wait with `recv_timeout`"),
            ("crates/jobs/src/tests.rs", 8, "`poll` limits a wait with an `Instant` deadline"),
            ("crates/jobs/src/tests.rs", 11,
             "`quick` limits a wait with an upper bound on `elapsed()`"),
            ("crates/jobs/src/tests.rs", 15, "`either` limits a wait with a `sleep` it races"),
            ("crates/jobs/src/tests.rs", 19,
             "`late` limits a wait with a check that `elapsed()` passed a limit"),
            ("crates/jobs/src/tests.rs", 24, "`meet` limits a wait with `wait_timeout`"),
        ])

    def test_production_code_and_inline_test_modules_are_told_apart(self):
        self.write("crates/jobs/src/lib.rs",
                   "async fn run() { tokio::time::timeout(LIMIT, work()).await; }\n"
                   "#[cfg(test)]\nmod tests {\n"
                   "    async fn waits() { tokio::time::timeout(LIMIT, work()).await; }\n}\n")
        self.assertEqual(self.found(), [
            ("crates/jobs/src/lib.rs", 4, "`waits` limits a wait with `timeout`"),
        ])

    def test_a_paused_clock_and_a_stall_aware_guard_pass(self):
        self.write("crates/jobs/src/tests.rs",
                   "#[tokio::test(start_paused = true)]\n"
                   "async fn expires() { tokio::time::timeout(LIMIT, idle()).await; }\n"
                   "async fn pauses() {\n    tokio::time::pause();\n"
                   "    tokio::time::timeout(LIMIT, idle()).await;\n}\n"
                   "fn receives(guard: HangGuard) { lines.recv_timeout(guard.remaining()); }\n"
                   "async fn resumes() {\n    tokio::time::pause();\n    tokio::time::resume();\n"
                   "    tokio::time::timeout(LIMIT, idle()).await;\n}\n")
        self.assertEqual(self.found(), [
            ("crates/jobs/src/tests.rs", 11, "`resumes` limits a wait with `timeout`"),
        ])

    def test_a_listed_function_passes_and_a_stale_entry_is_refused(self):
        self.write("crates/jobs/src/tests.rs",
                   "async fn reply() { tokio::time::timeout(LIMIT, read()).await; }\n")
        kept = {"kept": {"crates/jobs/src/tests.rs reply": "below the guard's crate",
                         "crates/jobs/src/tests.rs gone": "no longer there"}}
        self.assertEqual(self.found(kept), [
            (LISTING, 0, "`crates/jobs/src/tests.rs gone` is listed under [kept], but the "
             "function limits no wait by a plain clock: remove its entry"),
        ])

    def test_an_entry_without_a_reason_is_refused(self):
        self.write("crates/jobs/src/tests.rs",
                   "async fn reply() { tokio::time::timeout(LIMIT, read()).await; }\n")
        kept = {"kept": {"crates/jobs/src/tests.rs reply": " "}}
        self.assertEqual(self.found(kept), [
            (LISTING, 0, "`crates/jobs/src/tests.rs reply` gives no reason: say why its limit "
             "counts real time"),
        ])


if __name__ == "__main__":
    unittest.main()
