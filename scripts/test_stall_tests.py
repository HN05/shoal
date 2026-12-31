import os
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

import processes
import stall_tests

# A generous hang guard for what a test waits on.
WAIT_SECONDS = 60
SCRIPTS = Path(stall_tests.__file__).resolve().parent


def state(pid):
    """The first letter of the `ps` state of `pid`, or None once it is gone."""
    found = subprocess.run(["ps", "-o", "stat=", "-p", str(pid)], stdout=subprocess.PIPE,
                           text=True).stdout.strip()
    return found[:1] or None


class StallTestCase(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.directory = Path(directory.name)
        self.groups = set()

    def until(self, condition, waited_for):
        deadline = time.monotonic() + WAIT_SECONDS
        while not condition():
            if time.monotonic() >= deadline:
                self.fail(f"{waited_for} never happened:\n{self.own_processes()}")
            time.sleep(0.02)

    def own_processes(self):
        """The `ps` rows of the groups this test spawned and of its keepers,
        which name its directory."""
        header, *rows = subprocess.run(
            ["ps", "-axww", "-o", "pid,ppid,pgid,stat,wchan,args"], stdout=subprocess.PIPE,
            text=True).stdout.splitlines()
        return "\n".join([header] + [row for row in rows if int(row.split()[2]) in self.groups
                                     or str(self.directory) in row])

    def spawn(self, command, **options):
        """A process group led by `command`, killed when the test ends."""
        process = subprocess.Popen(command, start_new_session=True, stdin=subprocess.DEVNULL,
                                   **options)
        self.groups.add(process.pid)
        self.addCleanup(process.wait)
        self.addCleanup(self.kill_group, process.pid)
        return process

    @staticmethod
    def kill_group(pid):
        try:
            os.killpg(pid, signal.SIGKILL)
        except ProcessLookupError:
            pass

    def announced(self, script, **options):
        """`script` run by a shell as nextest runs a test. A shell stopped
        while it starts a program may never show as stopped, so a script whose
        state matters replaces the shell with `exec`."""
        return self.spawn([sys.executable, stall_tests.__file__, "announce", str(self.directory),
                           "sh", "-c", script, "--exact", "a::test"],
                          env={**os.environ, "NEXTEST_BINARY_ID": "some-crate"}, **options)

    def recorded(self):
        """How many stops the keeper has recorded."""
        path = self.directory / stall_tests.STALLS
        return path.read_text().count("\n") if path.exists() else 0

    def pid_in(self, name):
        path = self.directory / name
        self.until(lambda: path.exists() and path.read_text().endswith("\n"), f"writing {name}")
        return int(path.read_text())


class StopTreeTests(StallTestCase):
    def test_stops_a_test_with_what_it_started_and_resumes_both(self):
        bystander = self.spawn(["sleep", "300"])
        test = self.spawn(["sh", "-c", f"sleep 300 & echo $! > '{self.directory}/child'; wait"])
        child = self.pid_in("child")
        stopped = []

        stall_tests.stop_tree(stall_tests.Member.of(test.pid), stopped)

        self.assertEqual({member.pid for member in stopped}, {test.pid, child})
        self.until(lambda: state(test.pid) == "T" and state(child) == "T", "the stop")
        self.assertNotEqual(state(bystander.pid), "T")
        stall_tests.resume(stopped)
        self.assertNotIn(state(test.pid), ("T", None))
        self.assertNotIn(state(child), ("T", None))

    @unittest.skipUnless(sys.platform.startswith("linux"), "only Linux shows this wait as D")
    def test_holds_a_test_stopped_while_it_starts_a_program(self):
        # The new process opens the FIFO before its exec, which the kernel
        # has the test wait for: a signal reaches the test only after that.
        fifo, started = self.directory / "fifo", self.directory / "started"
        os.mkfifo(fifo)
        test = self.spawn(
            [sys.executable, "-c",
             "import os, pathlib, sys, time\n"
             "os.posix_spawn('/bin/sh', ['sh', '-c', ':'], os.environ,\n"
             "               file_actions=[(os.POSIX_SPAWN_OPEN, 0, sys.argv[1], os.O_RDONLY, 0)])\n"
             "pathlib.Path(sys.argv[2]).touch()\n"
             "time.sleep(300)\n", str(fifo), str(started)])
        self.until(lambda: len(processes.running_tree(test.pid)) == 2 and state(test.pid) == "D",
                   "the wait for the exec")
        _, child = processes.running_tree(test.pid)
        stopped = []

        stall_tests.stop_tree(stall_tests.Member.of(test.pid), stopped)

        self.assertEqual({member.pid for member in stopped}, {test.pid, child})
        self.until(lambda: state(child) == "T", "the stop")
        writer = os.open(fifo, os.O_RDWR)
        self.addCleanup(os.close, writer)
        self.assertEqual((state(test.pid), state(child)), ("D", "T"))
        self.assertFalse(started.exists())
        stall_tests.resume(stopped)
        self.until(started.exists, "the start of the program")
        self.assertNotIn(state(test.pid), ("T", None))

    def test_a_test_that_ended_first_is_not_stopped(self):
        test = self.spawn(["sleep", "300"])
        ended = stall_tests.Member.of(test.pid)
        test.kill()
        test.wait()
        keeper = stall_tests.Keeper(self.directory, stall_tests.Pause(3600, 0, 0))

        keeper.stop(0, {**ended.fields(), "binary": "some-crate", "test": "a::test"})

        self.assertEqual(self.recorded(), 0)
        self.assertIsNone(keeper.next_event())


class KeeperTests(StallTestCase):
    def test_stops_an_announced_test_and_continues_it_at_its_own_end(self):
        with stall_tests.KeeperProcess(self.directory, stall_tests.Pause(3600, 0, 0)) as keeper:
            test = self.announced("exec sleep 300")
            self.until(self.recorded, "the record")
            self.until(lambda: state(test.pid) == "T", "the stop")

            self.assertEqual(keeper.new_stalls(), {("some-crate", "a::test"): 0})
            self.assertEqual(keeper.new_stalls(), {})
            self.assertEqual(state(test.pid), "T")
        self.assertNotIn(state(test.pid), ("T", None))

    def test_continues_a_test_once_its_pause_is_over(self):
        with stall_tests.KeeperProcess(self.directory, stall_tests.Pause(0.2, 0, 0)) as keeper:
            test = self.announced(f"while [ ! -e '{self.directory}/go' ]; do sleep 0.05; done")
            self.until(self.recorded, "the stop")
            (self.directory / "go").touch()
            self.assertEqual(test.wait(WAIT_SECONDS), 0)
            self.assertIn(("some-crate", "a::test"), keeper.new_stalls())

    def test_a_killed_script_leaves_no_test_stopped_and_no_run(self):
        run = self.spawn(["sleep", "300"])
        script = self.spawn(
            [sys.executable, "-c",
             "import sys, time, stall_tests\n"
             "keeper = stall_tests.KeeperProcess(sys.argv[1], stall_tests.Pause(3600, 0, 0))\n"
             "with keeper:\n"
             "    keeper.watch(int(sys.argv[2]))\n"
             "    print('ready', flush=True)\n"
             "    time.sleep(3600)\n", str(self.directory), str(run.pid)],
            env={**os.environ, "PYTHONPATH": str(SCRIPTS)}, stdout=subprocess.PIPE, text=True)
        self.addCleanup(script.stdout.close)
        self.assertEqual(script.stdout.readline(), "ready\n")
        test = self.announced("exec sleep 300")
        self.until(lambda: state(test.pid) == "T", "the stop")

        script.kill()

        self.assertEqual(run.wait(WAIT_SECONDS), -signal.SIGTERM)
        self.assertNotIn(state(test.pid), ("T", None))

    def test_says_when_it_ended_before_the_script(self):
        with stall_tests.KeeperProcess(self.directory, None) as keeper:
            keeper.process.kill()
            keeper.process.wait()
            with self.assertRaises(stall_tests.KeeperEnded):
                keeper.new_stalls()
            with self.assertRaises(stall_tests.KeeperEnded):
                keeper.watch(os.getpid())
            self.assertFalse(keeper.close())

    def test_a_test_is_refused_without_a_keeper(self):
        os.mkfifo(self.directory / stall_tests.TESTS)
        test = self.announced(f"touch '{self.directory}/ran'", stderr=subprocess.DEVNULL)
        self.assertNotEqual(test.wait(WAIT_SECONDS), 0)
        self.assertFalse((self.directory / "ran").exists())

    def test_listing_a_binarys_tests_needs_no_keeper(self):
        listed = subprocess.run([sys.executable, stall_tests.__file__, "announce",
                                 str(self.directory), "echo", "--list"],
                                stdout=subprocess.PIPE, text=True, check=True).stdout
        self.assertEqual(listed, "--list\n")


class LinesTests(unittest.TestCase):
    def test_keeps_a_partial_line_until_its_rest_arrives(self):
        reader, writer = os.pipe()
        self.addCleanup(os.close, reader)
        lines = stall_tests.Lines(reader)
        os.write(writer, b'{"pid": 1}\n{"pi')
        self.assertEqual(lines.read(), [{"pid": 1}])
        os.write(writer, b'd": 2}\n')
        self.assertEqual(lines.read(), [{"pid": 2}])
        os.close(writer)
        self.assertIsNone(lines.read())


class RunningTreeTests(unittest.TestCase):
    def test_takes_the_tree_and_the_group_without_stopped_or_exited_processes(self):
        rows = [(1, 0, 1, "Ss"),
                (10, 1, 10, "S+"),   # The test, which leads its group.
                (11, 10, 10, "R"),
                (12, 11, 12, "S"),   # Its grandchild, in a group of its own.
                (13, 1, 10, "S"),    # Orphaned, but in the test's group.
                (14, 10, 10, "T"),   # Already stopped,
                (15, 14, 10, "S"),   # which leaves its child running.
                (16, 10, 10, "Z"),
                (20, 1, 20, "S")]    # Another test.
        found = processes.running_in_tree(rows, 10)
        self.assertEqual(found[0], 10)
        self.assertEqual(sorted(found), [10, 11, 12, 13, 15])

    def test_a_test_that_is_gone_has_no_tree(self):
        self.assertEqual(processes.running_in_tree([(1, 0, 1, "S")], 10), [])


if __name__ == "__main__":
    unittest.main()
