import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import profile_processes as profile


def process(role="daemon", cpu=0.0, kib=1024, threads=2, **thread_cpu):
    return {"role": role, "cpu": cpu, "kib": kib, "threads": threads, "thread_cpu": thread_cpu}


class RoleTests(unittest.TestCase):
    def test_names_the_command_without_its_flags_or_arguments(self):
        for argv, role in (
            (["/opt/shoal", "--state-dir", "/s", "daemon", "run", "--managed"], "daemon"),
            (["shoal", "--state-dir", "/s", "--text", "internal", "place-watch", "zmx"],
             "internal place-watch"),
            (["shoal", "run", "--", "cargo", "build"], "run"),
            (["shoal", "send", "a private message"], "send"),
            (["shoal"], "shoal"),
            (["python3", "shoal"], None),
            ([], None),
        ):
            self.assertEqual(profile.role(argv), role, argv)

    def test_reads_the_state_directory_a_command_names(self):
        self.assertEqual(profile.state_dir(["shoal", "--state-dir", "/s", "list"]), "/s")
        self.assertEqual(profile.state_dir(["shoal", "--state-dir=/s", "list"]), "/s")
        self.assertIsNone(profile.state_dir(["shoal", "list"]))


class ProcTests(unittest.TestCase):
    def test_reads_a_stat_line_whose_name_holds_parentheses(self):
        fields = ["S"] + ["0"] * 10 + ["250", "50"] + ["0"] * 6 + ["777"] + ["0"] * 5
        with mock.patch.object(profile, "TICKS", 100):
            self.assertEqual(profile.stat_fields(f"12 (a (b) c) {' '.join(fields)}"),
                             ("a (b) c", 3.0, 777))

    def test_counts_private_memory_in_ram_and_in_swap(self):
        status = "Name:\tshoal\nVmRSS:\t  900 kB\nRssAnon:\t  400 kB\nVmSwap:\t  50 kB\n"
        self.assertEqual(profile.private_kib(status), 450)

    def test_a_thread_that_ended_leaves_the_others(self):
        with tempfile.TemporaryDirectory() as tasks:
            for thread, fields in (("1", ["S"] + ["0"] * 25), ("2", None)):
                (Path(tasks) / thread).mkdir()
                if fields:
                    (Path(tasks) / thread / "stat").write_text(f"1 (store) {' '.join(fields)}")
            self.assertEqual(profile.read_threads(Path(tasks)), [("store", 0.0, 0)])

    @unittest.skipUnless(Path("/proc/self/stat").exists(), "needs /proc")
    def test_samples_the_processes_of_one_state_directory(self):
        with tempfile.TemporaryDirectory() as directory:
            program = Path(directory) / "shoal"
            program.symlink_to(sys.executable)
            sleep = "import time; print(flush=True); time.sleep(600)"
            started = [subprocess.Popen([program, "-c", sleep, "--state-dir", state, "watch"],
                                        stdout=subprocess.PIPE)
                       for state in (directory, "/elsewhere")]
            try:
                for child in started:
                    child.stdout.readline()
                (Path(directory) / "daemon.lock").write_text(json.dumps({"pid": os.getpid()}))
                found = profile.sample(Path(directory))
            finally:
                for child in started:
                    child.kill()
                    child.communicate()
        self.assertEqual([entry["pid"] for entry in found.values()], [started[0].pid])


class UsageTests(unittest.TestCase):
    def test_sums_each_roles_cost_between_the_samples(self):
        before = {"1:1": process(cpu=10.0, store=4.0),
                  "2:1": process("watch", cpu=1.0),
                  "3:1": process("watch", cpu=5.0)}
        after = {"1:1": process(cpu=12.0, kib=4096, store=5.0),
                 "2:1": process("watch", cpu=1.5),
                 "4:1": process("watch", cpu=0.5)}
        roles = profile.usage(before, after, 10.0)
        self.assertEqual(roles["daemon"], {"count": 1, "cpu": 200.0, "kib": 4096, "threads": 2,
                                           "thread_cpu": {"store": 100.0}})
        self.assertEqual((roles["watch"]["count"], roles["watch"]["cpu"], roles["watch"]["kib"]),
                         (2, 100.0, 2048))


class ReportTests(unittest.TestCase):
    ROLES = profile.usage({}, {"1:1": process(cpu=1.0, store=0.5), "2:1": process("watch", 0.5),
                               "3:1": process("watch", 0.5)}, 10.0)

    def test_lists_roles_their_total_and_the_daemons_threads(self):
        rows = [line.split() for line in profile.report(self.ROLES)]
        self.assertEqual(rows[1], ["daemon", "1", "100.0", "1.0", "2"])
        self.assertEqual(rows[2], ["watch", "2", "100.0", "2.0", "4"])
        self.assertEqual(rows[3], ["all", "3", "200.0", "3.0", "6"])
        self.assertEqual(rows[-1], ["store", "50.0"])

    def test_compares_totals_and_each_processs_share(self):
        fewer = profile.usage({}, {"2:1": process("watch", 0.1)}, 10.0)
        rows = {line.split()[0]: line.split()[1:]
                for line in profile.compared(self.ROLES, fewer)[1:]}
        self.assertEqual(rows["watch"], "2 → 1 100.0 → 10.0 50.0 → 10.0 2.0 → 1.0 1.0 → 1.0".split())
        self.assertEqual(rows["daemon"][:3], ["1", "→", "-"])


if __name__ == "__main__":
    unittest.main()
