from pathlib import Path
import tempfile
import unittest

import check_libc as check

LISTING = f"scripts/{check.ALLOWED.name}"


class CheckLibcTests(unittest.TestCase):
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
                check.problems(self.root, listing or {})]

    def test_each_call_type_and_constant_is_refused_with_its_line(self):
        self.write("crates/core/src/signals.rs",
                   "fn stop(pid: libc::pid_t) {\n"
                   "    unsafe { libc::kill(pid, libc::SIGTERM) };\n}\n")
        self.assertEqual(self.found(), [
            ("crates/core/src/signals.rs", 1, "uses `libc::pid_t`"),
            ("crates/core/src/signals.rs", 2, "uses `libc::SIGTERM`"),
            ("crates/core/src/signals.rs", 2, "uses `libc::kill`"),
        ])

    def test_tests_and_files_outside_the_crates_are_read(self):
        self.write("crates/core/src/signals/tests.rs",
                   "fn own() -> u32 { unsafe { libc::getuid() } }\n")
        self.write("tests/integration/support.rs", "const HUP: i32 = libc::SIGHUP;\n")
        self.assertEqual(self.found(), [
            ("crates/core/src/signals/tests.rs", 1, "uses `libc::getuid`"),
            ("tests/integration/support.rs", 1, "uses `libc::SIGHUP`"),
        ])

    def test_imports_and_paths_through_another_crate_are_refused(self):
        self.write("crates/core/src/imports.rs",
                   "use libc::{c_int, termios as Settings};\n"
                   "use ::libc::getpid;\n"
                   "fn group() -> i32 { unsafe { nix::libc::getpgrp() } }\n")
        self.assertEqual(self.found(), [
            ("crates/core/src/imports.rs", 1, "uses `libc::c_int`"),
            ("crates/core/src/imports.rs", 1, "uses `libc::termios`"),
            ("crates/core/src/imports.rs", 2, "uses `libc::getpid`"),
            ("crates/core/src/imports.rs", 3, "uses `libc::getpgrp`"),
        ])

    def test_a_glob_import_or_another_name_for_libc_is_refused(self):
        self.write("crates/core/src/hidden.rs",
                   "use libc::*;\n"
                   "use libc as sys;\n"
                   "extern crate libc as c;\n"
                   "use libc::{self as raw, kill};\n"
                   "use ::libc::{getpid, *};\n"
                   "use libc::{self};\n")
        listing = {"pending": {"core": ["crates/core/src/hidden.rs getpid",
                                        "crates/core/src/hidden.rs kill"]}}
        self.assertEqual(self.found(listing), [
            ("crates/core/src/hidden.rs", line, check.HIDES) for line in range(1, 6)])

    def test_comments_strings_other_paths_and_build_output_pass(self):
        self.write("crates/core/src/notes.rs",
                   "// Calls libc::kill through rustix.\n"
                   "/// See `libc::signal`.\n"
                   "const NAME: &str = \"libc::waitpid\";\n"
                   "fn pid() -> rustix::process::Pid { mylibc::getpid() }\n")
        self.write("target/debug/build/out.rs", "fn f() { libc::abort() }\n")
        self.write(".cargo/registry/src/lib.rs", "fn f() { libc::abort() }\n")
        self.assertEqual(self.found(), [])

    def test_a_kept_or_pending_use_passes(self):
        self.write("crates/core/src/spawn.rs",
                   "unsafe { libc::posix_spawn(pid, path, actions, attributes, argv, envp) };\n"
                   "unsafe { libc::setsid() };\n")
        listing = {
            "kept": {"crates/core/src/spawn.rs posix_spawn": "rustix has no `posix_spawn`"},
            "pending": {"core": ["crates/core/src/spawn.rs setsid"]},
        }
        self.assertEqual(self.found(listing), [])

    def test_an_entry_another_file_or_item_holds_does_not_pass(self):
        self.write("crates/core/src/spawn.rs", "unsafe { libc::setsid() };\n")
        self.write("crates/core/src/other.rs", "unsafe { libc::setsid() };\n")
        listing = {"pending": {"core": ["crates/core/src/spawn.rs setsid"]}}
        self.assertEqual(self.found(listing), [
            ("crates/core/src/other.rs", 1, "uses `libc::setsid`"),
        ])

    def test_an_entry_that_matches_nothing_fails(self):
        listing = {
            "kept": {"crates/core/src/gone.rs dlopen": "rustix loads no libraries"},
            "pending": {"core": ["crates/core/src/gone.rs kill"]},
        }
        self.assertEqual(self.found(listing), [
            (LISTING, 0, "`crates/core/src/gone.rs dlopen` is listed under [kept], but the "
             "file uses no such item: remove its entry"),
            (LISTING, 0, "`crates/core/src/gone.rs kill` is listed under [pending.core], but "
             "the file uses no such item: remove its entry"),
        ])

    def test_a_kept_use_without_a_reason_fails(self):
        self.write("crates/core/src/load.rs", "unsafe { libc::dlopen(path, flags) };\n")
        listing = {"kept": {"crates/core/src/load.rs dlopen": " "}}
        self.assertEqual(self.found(listing), [
            (LISTING, 0, "`crates/core/src/load.rs dlopen` gives no reason: say what `rustix` "
             "lacks"),
        ])

    def test_a_use_listed_twice_fails(self):
        self.write("crates/core/src/load.rs", "unsafe { libc::dlopen(path, flags) };\n")
        listing = {
            "kept": {"crates/core/src/load.rs dlopen": "rustix loads no libraries"},
            "pending": {"core": ["crates/core/src/load.rs dlopen"]},
        }
        self.assertEqual(self.found(listing), [
            (LISTING, 0, "`crates/core/src/load.rs dlopen` is listed twice: keep one entry"),
        ])


if __name__ == "__main__":
    unittest.main()
