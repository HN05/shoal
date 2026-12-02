from pathlib import Path
import tempfile
import unittest

import check_process_globals as check

DIRECTORIES = ("crates/core/",)
LISTING = f"scripts/{check.ALLOWED.name}"
READS = ("reads the environment with `env::{}` outside the startup modules: take the value "
         "from the process's context")
CHANGES = "changes the environment with `env::{}`: build a child's environment on its `Command`"


class CheckProcessGlobalsTests(unittest.TestCase):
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
                check.problems(self.root, DIRECTORIES, listing or {})]

    def test_a_static_that_holds_what_can_change_is_refused_with_its_line(self):
        self.write("crates/core/src/hosts.rs",
                   "use std::sync::{LazyLock, RwLock};\n\n"
                   "static LEARNED: LazyLock<RwLock<HashMap<String, Kind>>> =\n"
                   "    LazyLock::new(Default::default);\n"
                   "fn next() -> u64 {\n"
                   "    static NEXT: std::sync::atomic::AtomicU64 = AtomicU64::new(0);\n"
                   "    NEXT.fetch_add(1, Ordering::Relaxed)\n}\n"
                   "static mut COUNT: u32 = 0;\n")
        self.assertEqual(self.found(), [
            ("crates/core/src/hosts.rs", 3, "static `LEARNED` holds `LazyLock`"),
            ("crates/core/src/hosts.rs", 6, "static `NEXT` holds `AtomicU64`"),
            ("crates/core/src/hosts.rs", 9, "`COUNT` is a `static mut`"),
        ])

    def test_every_thread_local_and_task_local_is_refused(self):
        self.write("crates/core/src/held.rs",
                   "tokio::task_local! {\n    static HELD: ();\n}\n"
                   "thread_local! {\n"
                   "    static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };\n}\n")
        self.assertEqual(self.found(), [
            ("crates/core/src/held.rs", 2, "`HELD` is a task-local"),
            ("crates/core/src/held.rs", 5, "`BUFFER` is a thread-local"),
        ])

    def test_a_static_whose_value_cannot_change_and_a_static_lifetime_pass(self):
        self.write("crates/core/src/formats.rs",
                   "static CLAUDE: ResultFormat = ResultFormat { name: \"claude\" };\n"
                   "static NONE: BTreeMap<String, OsString> = BTreeMap::new();\n"
                   "fn format(name: &str) -> &'static ResultFormat { &CLAUDE }\n"
                   "fn spawn(work: impl Future + Send + 'static) {}\n")
        self.assertEqual(self.found(), [])

    def test_a_read_of_the_environment_outside_a_startup_module_is_refused(self):
        self.write("crates/core/src/output.rs",
                   "use std::env::{self, var_os};\n\n"
                   "fn color() -> bool {\n"
                   "    std::env::var_os(\"NO_COLOR\").is_none() && env::var(\"TERM\").is_ok()\n}\n")
        self.assertEqual(self.found(), [
            ("crates/core/src/output.rs", 1, READS.format("var_os")),
            ("crates/core/src/output.rs", 4, READS.format("var_os")),
            ("crates/core/src/output.rs", 4, READS.format("var")),
        ])

    def test_a_change_to_the_environment_is_refused_even_in_a_startup_module(self):
        self.write("crates/core/src/entry.rs",
                   "fn start() {\n    let plan = std::env::var_os(PLAN);\n"
                   "    unsafe { std::env::remove_var(PLAN) };\n"
                   "    unsafe { env::set_var(OTHER, \"1\") };\n}\n")
        listing = {"startup": {"crates/core/src/entry.rs": "the CLI's command line"}}
        self.assertEqual(self.found(listing), [
            ("crates/core/src/entry.rs", 3, CHANGES.format("remove_var")),
            ("crates/core/src/entry.rs", 4, CHANGES.format("set_var")),
        ])

    def test_comments_strings_and_test_code_keep_nothing(self):
        self.write("crates/core/src/capacity.rs",
                   "// static OLD: Mutex<u32>, read with std::env::var(\"X\").\n"
                   "const HELP: &str = \"set env::var_os(PATH) in a static Mutex\";\n"
                   "#[cfg(any(test, feature = \"test-support\"))]\n"
                   "static FAKE_DISK_FREE: std::sync::OnceLock<u64> = OnceLock::new();\n"
                   "#[cfg(test)]\nthread_local! {\n    static DECODED: Cell<usize> = Cell::new(0);\n}\n"
                   "#[cfg(feature = \"test-support\")]\n#[allow(unsafe_code)]\n"
                   "pub unsafe fn forget(names: &[&str]) {\n"
                   "    for name in names {\n        unsafe { std::env::remove_var(name) };\n    }\n}\n"
                   "fn hold() {\n    #[cfg(any(test, feature = \"test-support\"))]\n"
                   "    WAITING.notify_one();\n}\n"
                   "#[cfg(test)]\nmod inline {\n    static SEEN: AtomicBool = AtomicBool::new(false);\n}\n")
        self.write("crates/core/src/capacity/tests.rs", "static SET: Mutex<()> = Mutex::new(());\n")
        self.write("crates/core/src/test_support.rs", "fn home() { std::env::var_os(\"HOME\"); }\n")
        self.assertEqual(self.found(), [])

    def test_listed_statics_startup_modules_and_offenders_pass(self):
        self.write("crates/core/src/status.rs",
                   "static ANSWERS: LazyLock<Mutex<HashMap<Key, bool>>> = LazyLock::new(Default::default);\n")
        self.write("crates/core/src/cli.rs", "fn output() { std::env::var_os(OUTPUT); }\n")
        self.write("crates/core/src/env.rs",
                   "static QUEUE_ENTRY: OnceLock<Id> = OnceLock::new();\n"
                   "fn take() { std::env::var(ENTRY); unsafe { std::env::remove_var(ENTRY) }; }\n")
        listing = {
            "startup": {"crates/core/src/cli.rs": "the CLI's command line"},
            "statics": {"crates/core/src/status.rs ANSWERS": "answers keyed by commit IDs"},
            "removes": {"4246": ["crates/core/src/env.rs QUEUE_ENTRY",
                                 "crates/core/src/env.rs env::var",
                                 "crates/core/src/env.rs env::set_var"]},
        }
        self.assertEqual(self.found(listing), [])

    def test_an_entry_whose_file_keeps_no_such_state_is_stale(self):
        self.write("crates/core/src/status.rs", "fn merged() {}\n")
        listing = {"startup": {"crates/core/src/cli.rs": "the CLI's command line"},
                   "statics": {"crates/core/src/status.rs ANSWERS": "answers keyed by commit IDs"},
                   "removes": {"4246": ["crates/core/src/status.rs env::set_var"]}}
        stale = "but the file keeps no such state: remove its entry"
        self.assertEqual(self.found(listing), [
            (LISTING, 0, f"`crates/core/src/cli.rs env::var` is listed under [startup], {stale}"),
            (LISTING, 0, "`crates/core/src/status.rs ANSWERS` is listed under [statics], "
                         f"{stale}"),
            (LISTING, 0, "`crates/core/src/status.rs env::set_var` is listed under "
                         f"[removes.4246], {stale}"),
        ])

    def test_the_listing_refuses_doubles_missing_reasons_environment_statics_and_no_issue(self):
        self.write("crates/core/src/cli.rs", "fn output() { std::env::var_os(OUTPUT); }\n")
        self.write("crates/core/src/status.rs", "static ANSWERS: Mutex<bool> = Mutex::new(false);\n")
        listing = {"startup": {"crates/core/src/cli.rs": " "},
                   "statics": {"crates/core/src/status.rs ANSWERS": "",
                               "crates/core/src/cli.rs env::var": "the output setting"},
                   "removes": {"hosts": ["crates/core/src/status.rs ANSWERS"]}}
        self.assertEqual([reason.split(": ")[0] for _, _, reason in self.found(listing)], [
            "`crates/core/src/cli.rs env::var` is listed twice",
            "`crates/core/src/cli.rs env::var` names no static",
            "`crates/core/src/cli.rs` gives no reason",
            "`crates/core/src/status.rs ANSWERS` gives no reason",
            "`crates/core/src/status.rs ANSWERS` is listed twice",
            "`removes.hosts` names no issue",
        ])


if __name__ == "__main__":
    unittest.main()
