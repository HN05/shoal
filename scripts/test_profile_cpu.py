import os
import struct
import subprocess
import unittest
from pathlib import Path

import profile_cpu as profile


def record(kind, *chain):
    body = struct.pack(f"<Q{len(chain)}Q", len(chain), *chain)
    return struct.pack("<IHH", kind, 0, 8 + len(body)) + body


class RecordTests(unittest.TestCase):
    def test_reads_the_chains_of_samples_without_context_marks(self):
        user = 2 ** 64 - 512
        data = record(9, user, 16, 32) + record(1, 1) + record(9, user, 48)
        self.assertEqual(profile.records(data), ([[16, 32], [48]], 0))

    def test_stops_at_a_record_cut_short(self):
        self.assertEqual(profile.records(record(9, 16) + record(9, 32)[:-4]), ([[16]], 0))

    def test_counts_the_samples_the_kernel_lost(self):
        lost = struct.pack("<IHHQQ", 2, 0, 24, 1, 7)
        self.assertEqual(profile.records(lost + record(9, 16) + lost), ([[16]], 14))

    def test_warns_of_what_the_figures_leave_out(self):
        self.assertEqual(profile.shortfall(0, {}), [])
        warnings = profile.shortfall(3, {"12": PermissionError(1, "refused")})
        self.assertIn("3 samples", warnings[0])
        self.assertIn("1 threads", warnings[1])


class CostTests(unittest.TestCase):
    def test_counts_a_recursive_function_once_per_stack(self):
        own, total = profile.costs([["leaf", "walk", "walk", "main"], ["walk", "main"]])
        self.assertEqual(own, {"leaf": 1, "walk": 1})
        self.assertEqual(total, {"leaf": 1, "walk": 2, "main": 2})

    def test_names_a_function_without_hashes_or_closures(self):
        self.assertEqual(profile.plain("tokio[c8b19ac647590cb]::run::{closure#0}::{closure#1}"),
                         "tokio::run")
        self.assertEqual(profile.plain("a::b::{{closure}}::h0123456789abcdef"), "a::b")


@unittest.skipUnless(Path("/proc/self/maps").exists(), "needs /proc")
class ImageTests(unittest.TestCase):
    def test_finds_the_binary_a_process_runs(self):
        images = profile.Images(os.getpid())
        self.assertIn(images.binary, [path for *_, path in images.maps])

    def test_a_process_has_threads_only_until_it_ends(self):
        self.assertIn(str(os.getpid()), profile.running_threads(os.getpid()))
        ended = subprocess.Popen(["true"])
        ended.wait()
        self.assertEqual(profile.running_threads(ended.pid), [])


if __name__ == "__main__":
    unittest.main()
