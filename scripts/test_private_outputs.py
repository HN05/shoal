import contextlib
import json
import os
import signal
import subprocess
import sys
import tempfile
import textwrap
import time
import unittest
import uuid
from pathlib import Path
from unittest import mock

import private_outputs
from private_outputs import NoOutputs

SCRIPTS = Path(__file__).resolve().parent
# A generous hang guard for what a test waits on.
WAIT_SECONDS = 120
# Building all packages gives `app` the feature that building it alone does
# not, so each selection links another program to the same path. The test reads
# the path as tests/integration/support/mod.rs does, and holds its first
# process until the other selection is built when $HOLD names a directory.
WORKSPACE = {
    "Cargo.toml": """
        [workspace]
        members = ["other", "shared"]
        default-members = [".", "other", "shared"]
        [package]
        name = "app"
        version = "0.1.0"
        edition = "2024"
        [dependencies]
        shared = { path = "shared" }
        """,
    "src/main.rs": """
        fn main() {
            println!("{}", if shared::EXTRA { "all" } else { "alone" });
            std::io::stdin().read_line(&mut String::new()).unwrap();
            assert!(std::env::current_exe().unwrap().exists(), "the program is gone");
        }
        """,
    "tests/starts.rs": """
        use std::io::{BufRead, BufReader, Write};
        use std::path::PathBuf;
        use std::process::{Command, Stdio};

        #[test]
        fn starts_one_program() {
            let app = std::env::var("CARGO_BIN_EXE_app")
                .unwrap_or_else(|_| env!("CARGO_BIN_EXE_app").to_owned());
            let start = || {
                let mut child = Command::new(&app)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .spawn()
                    .unwrap();
                let mut variant = String::new();
                BufReader::new(child.stdout.take().unwrap()).read_line(&mut variant).unwrap();
                (child, variant)
            };
            let expected = std::env::var("VARIANT").unwrap() + "\\n";
            let (mut first, variant) = start();
            assert_eq!(variant, expected);
            if let Some(hold) = std::env::var_os("HOLD").map(PathBuf::from) {
                std::fs::write(hold.join("started"), &app).unwrap();
                while hold.exists() && !hold.join("built").exists() {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
            first.stdin.take().unwrap().write_all(b"\\n").unwrap();
            assert!(first.wait().unwrap().success(), "the first process lost its program");
            let (mut last, variant) = start();
            drop(last.stdin.take());
            assert_eq!(variant, expected);
            assert!(last.wait().unwrap().success());
        }
        """,
    "shared/Cargo.toml": """
        [package]
        name = "shared"
        version = "0.1.0"
        edition = "2024"
        [features]
        extra = []
        """,
    "shared/src/lib.rs": 'pub const EXTRA: bool = cfg!(feature = "extra");',
    "other/Cargo.toml": """
        [package]
        name = "other"
        version = "0.1.0"
        edition = "2024"
        [dependencies]
        shared = { path = "../shared", features = ["extra"] }
        """,
    "other/src/lib.rs": "pub use shared::EXTRA;",
}


def until(condition, waited_for):
    deadline = time.monotonic() + WAIT_SECONDS
    while not condition():
        if time.monotonic() > deadline:
            raise AssertionError(f"{waited_for} never happened")
        time.sleep(0.02)


class DirectoryCase(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name).resolve()


class ArgumentTests(unittest.TestCase):
    def test_takes_the_target_directory_out_of_the_options(self):
        for given in (["--target-dir", "/t"], ["--target-dir=/t"],
                      ["--target-dir", "/a", "--target-dir=/t"]):
            self.assertEqual(private_outputs.split_target_directory(["-p", "a", *given, "b"]),
                             ("/t", ["-p", "a", "b"]))

    def test_leaves_the_test_binaries_arguments_alone(self):
        arguments = ["-p", "a", "--", "--target-dir", "/t", "--config", "a=1"]
        self.assertEqual(private_outputs.split_target_directory(arguments), (None, arguments))
        self.assertEqual(private_outputs.config_arguments(arguments), [])

    def test_refuses_a_target_directory_without_a_value(self):
        for given in (["--target-dir"], ["--target-dir="]):
            with self.assertRaises(NoOutputs):
                private_outputs.split_target_directory(given)

    def test_finds_the_config_that_can_name_directories(self):
        self.assertEqual(
            private_outputs.config_arguments(["--config", "a=1", "-p", "b", "--config=c=2"]),
            ["--config", "a=1", "--config=c=2"])


class SlotTests(DirectoryCase):
    def hold(self, number):
        lock = private_outputs.acquire(self.root, number)
        self.assertIsNotNone(lock)
        return lock

    def program(self, lock):
        """A file in a new directory of the held slot, as a run writes it."""
        program = private_outputs.create_directory(self.root, lock) / "debug" / "app"
        program.parent.mkdir()
        program.touch()
        return program

    def test_a_held_slot_is_neither_given_nor_cleared(self):
        lock = self.hold(0)
        self.addCleanup(os.close, lock)
        program = self.program(lock)
        number, other = private_outputs.first_free(self.root)
        os.close(other)
        self.assertEqual(number, 1)
        self.assertTrue(program.exists())

    def test_a_slot_a_killed_run_left_is_cleared_for_the_next(self):
        lock = self.hold(0)
        program = self.program(lock)
        os.close(lock)
        os.close(self.hold(0))
        self.assertEqual(os.listdir(self.root), ["0.lock"])
        self.assertFalse(program.exists())

    def test_a_slot_whose_directory_is_gone_stays_usable(self):
        (self.root / "0.lock").write_text(f"run-{'0' * 32}")
        os.close(self.hold(0))

    def test_a_child_that_inherited_the_lock_keeps_the_slot(self):
        lock = self.hold(0)
        program = self.program(lock)
        child = subprocess.Popen(["cat"], stdin=subprocess.PIPE, pass_fds=[lock])
        os.close(lock)
        self.assertIsNone(private_outputs.acquire(self.root, 0))
        self.assertTrue(program.exists())
        child.communicate()
        os.close(self.hold(0))
        self.assertFalse(program.exists())

    def test_a_link_in_place_of_a_runs_directory_is_not_followed(self):
        kept = self.root / "kept"
        kept.mkdir()
        (kept / "file").touch()
        lock = self.hold(0)
        directory = private_outputs.create_directory(self.root, lock)
        os.close(lock)
        directory.rmdir()
        directory.symlink_to(kept)
        with self.assertRaises(OSError):
            private_outputs.acquire(self.root, 0)
        self.assertTrue((kept / "file").exists())


class UnownedContentTests(DirectoryCase):
    """What was there before a run stays as it was."""

    def setUp(self):
        super().setUp()
        self.target = self.root / "target"
        self.target.mkdir()
        directories = private_outputs.Directories(self.target, self.target)
        found = mock.patch.object(private_outputs, "cargo_directories", lambda *_: directories)
        found.start()
        self.addCleanup(found.stop)

    def fill(self, directory):
        """Files where slots of this or a simpler scheme would be."""
        files = [directory / "0" / "file", directory / "run-mine" / "file",
                 directory / f"run-{'0' * 32}" / "file", directory / "0.lock"]
        for path in files:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("mine")
        return files

    def run_once(self):
        with private_outputs.private_outputs([]) as outputs:
            directory = Path(outputs.arguments[1])
            (directory / "program").touch()
        self.assertFalse(directory.exists())
        return directory

    def test_a_run_beside_unowned_files_keeps_them(self):
        files = self.fill(self.target / private_outputs.SLOTS)
        for _ in range(2):
            self.assertEqual(self.run_once().parent, self.target / private_outputs.SLOTS)
        self.assertEqual([path.read_text() for path in files], ["mine"] * len(files))

    def test_a_run_clears_every_slot_that_killed_runs_left(self):
        slots = self.target / private_outputs.SLOTS
        slots.mkdir()
        held, left = (private_outputs.acquire(slots, number) for number in (1, 2))
        kept, gone = (private_outputs.create_directory(slots, lock) for lock in (held, left))
        os.close(left)
        self.run_once()
        self.assertEqual((kept.exists(), gone.exists()), (True, False))
        os.close(held)

    def test_a_name_already_taken_is_refused_and_untouched(self):
        taken = uuid.uuid4()
        file = self.target / private_outputs.SLOTS / f"run-{taken.hex}" / "file"
        file.parent.mkdir(parents=True)
        file.touch()
        with mock.patch.object(private_outputs.uuid, "uuid4", lambda: taken):
            with self.assertRaises(FileExistsError):
                self.run_once()
        self.run_once()
        self.assertTrue(file.exists())

    def test_a_linked_parent_is_refused_and_untouched(self):
        elsewhere = self.root / "elsewhere"
        files = self.fill(elsewhere)
        before = sorted(elsewhere.rglob("*"))
        (self.target / private_outputs.SLOTS).symlink_to(elsewhere)
        with self.assertRaisesRegex(NoOutputs, "symbolic link"):
            self.run_once()
        self.assertEqual(sorted(elsewhere.rglob("*")), before)
        self.assertEqual([path.read_text() for path in files], ["mine"] * len(files))


class NextestTests(DirectoryCase):
    """Real nextest runs in a small workspace without dependencies to fetch."""

    def setUp(self):
        super().setUp()
        self.workspace = self.root / "workspace"
        for path, text in WORKSPACE.items():
            path = self.workspace / path
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(textwrap.dedent(text))
        self.target = self.workspace / "target"
        # The caller's own Cargo settings, such as a CI job's target directory
        # or a compiler wrapper, have no part here.
        self.env = {name: value for name, value in os.environ.items()
                    if not name.startswith(("CARGO_", "NEXTEST", "RUSTC", "RUSTFLAGS", "GIT_"))}
        for name in ("CARGO_HOME", "CARGO_NET_OFFLINE"):
            if name in os.environ:
                self.env[name] = os.environ[name]
        self.env["CARGO_NET_OFFLINE"] = "true"
        self.cargo("generate-lockfile")

    def cargo(self, *arguments):
        done = subprocess.run(["cargo", *arguments], cwd=self.workspace, env=self.env, text=True,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        self.assertEqual(done.returncode, 0, done.stdout)
        return done.stdout

    def start(self, script, variant, hold=None):
        """Run Python `script` in the workspace, as one of our scripts would."""
        env = {**self.env, "VARIANT": variant, "PYTHONPATH": str(SCRIPTS)}
        if hold:
            hold.mkdir()
            env["HOLD"] = str(hold)
            # Lets the test end when this one fails before it does.
            self.addCleanup((hold / "built").touch)
        output = tempfile.TemporaryFile("w+")
        self.addCleanup(output.close)
        process = subprocess.Popen([sys.executable, "-c", textwrap.dedent(script)],
                                   cwd=self.workspace, env=env, text=True, stdout=output,
                                   stderr=subprocess.STDOUT, start_new_session=True)
        process.log = output
        self.addCleanup(self.end_group, process)
        return process

    @staticmethod
    def end_group(process):
        with contextlib.suppress(ProcessLookupError, PermissionError):
            os.killpg(process.pid, signal.SIGKILL)
        process.wait()

    def affected(self, *arguments, **options):
        """The affected-test command, with every test affected."""
        return self.start(f"""
            import sys, test_affected
            test_affected.affected_tests = lambda base: test_affected.ALL
            sys.argv[1:] = {list(arguments)!r}
            sys.exit(test_affected.main())
            """, "all", **options)

    def repeat(self, *arguments, **options):
        """Two rounds of the repeat script, for `app` alone."""
        return self.start(f"""
            import sys, repeat_tests
            repeat_tests.ROOT = {str(self.workspace)!r}
            sys.exit(repeat_tests.main(["all()", "--rounds", "2", "--", "-p", "app",
                                        *{list(arguments)!r}]))
            """, "alone", **options)

    def finish(self, process):
        process.wait(WAIT_SECONDS)
        process.log.seek(0)
        return process.returncode, process.log.read()

    def started(self, process, hold):
        """The program a held test runs, once it runs."""
        def there():
            if process.poll() is not None:
                self.fail(self.finish(process)[1])
            return (hold / "started").exists() and (hold / "started").read_text()
        until(there, "the test's start")
        return Path((hold / "started").read_text())

    def test_overlapping_scripts_keep_their_programs(self):
        # The build of a warm workspace is the one both runs start from.
        self.cargo("nextest", "run", "--no-run")
        warm = self.programs()
        hold = self.root / "affected"
        affected = self.affected(hold=hold)
        app = self.started(affected, hold)
        self.assertEqual(self.programs(), warm)
        before = app.stat()

        status, output = self.finish(self.repeat())
        self.assertEqual(status, 0, output)
        self.cargo("nextest", "run", "--no-run", "-p", "app")

        self.assertEqual(len(self.programs()), len(warm) + 1)
        self.assertTrue(os.path.samestat(before, app.stat()))
        (hold / "built").touch()
        status, output = self.finish(affected)
        self.assertEqual(status, 0, output)
        self.assertFalse(app.exists())

    def test_a_repeat_run_keeps_its_program_beside_an_affected_run(self):
        hold = self.root / "repeat"
        repeat = self.repeat(hold=hold)
        app = self.started(repeat, hold)
        before = app.stat()
        status, output = self.finish(self.affected())
        self.assertEqual(status, 0, output)
        self.assertTrue(os.path.samestat(before, app.stat()))
        (hold / "built").touch()
        status, output = self.finish(repeat)
        self.assertEqual(status, 0, output)

    def test_cargo_alone_replaces_a_running_program(self):
        """What the scripts avoid, which the test above has to notice."""
        hold = self.root / "plain"
        run = self.start("import subprocess, sys\n"
                         "sys.exit(subprocess.run(['cargo', 'nextest', 'run']).returncode)",
                         "all", hold=hold)
        app = self.started(run, hold)
        running = app.stat()
        self.cargo("nextest", "run", "--no-run", "-p", "app")
        self.assertFalse(os.path.samestat(running, app.stat()))
        (hold / "built").touch()
        status, output = self.finish(run)
        self.assertNotEqual(status, 0, output)

    def test_an_interrupted_script_leaves_the_slot_to_its_live_test(self):
        hold = self.root / "interrupted"
        script = self.affected(hold=hold)
        app = self.started(script, hold)
        script.kill()
        script.wait()
        self.assertTrue(app.exists())

        status, output = self.finish(self.affected())
        self.assertEqual(status, 0, output)
        self.assertTrue(app.exists())

        # nextest leads the rest of the script's group, and its test one of its own.
        self.end_group(script)
        slots = self.target / private_outputs.SLOTS
        directory = app.relative_to(slots).parts[0]
        (number,) = [int(lock.stem) for lock in slots.glob("*.lock")
                     if lock.read_text() == directory]

        def cleared():
            if (lock := private_outputs.acquire(slots, number)) is None:
                return False
            os.close(lock)
            return True
        self.assertFalse(cleared())
        self.assertTrue(app.exists())
        (hold / "built").touch()
        until(cleared, "the release of the slot")
        self.assertFalse(app.exists())

    def test_a_callers_directories_hold_the_slots_and_keep_their_files(self):
        named = self.root / "named"
        for arguments in (["--target-dir", str(named)],
                          ["--config", f"build.target-dir={json.dumps(str(named))}"]):
            with self.subTest(arguments):
                self.cargo("nextest", "run", "--no-run", *arguments)
                program = named / "debug" / "app"
                before = program.stat()
                hold = self.root / f"hold-{len(arguments[1])}"
                run = self.affected(*arguments, hold=hold)
                app = self.started(run, hold)
                (hold / "built").touch()
                status, output = self.finish(run)
                self.assertEqual(status, 0, output)
                self.assertTrue(app.is_relative_to(named / private_outputs.SLOTS), app)
                self.assertTrue(os.path.samestat(before, program.stat()))
        self.assertFalse(self.target.exists())

    def test_a_callers_build_directory_stays_in_use(self):
        build = self.root / "build"
        self.env["CARGO_BUILD_BUILD_DIR"] = str(build)
        status, output = self.finish(self.affected())
        self.assertEqual(status, 0, output)
        self.assertTrue(self.programs(build))
        self.assertFalse(self.programs())

    def programs(self, build=None):
        """The `app` programs built so far, by inode, one for each selection."""
        return {path.stat().st_ino for path in (build or self.target).glob("debug/build/app/*/out/app")}


if __name__ == "__main__":
    unittest.main()
