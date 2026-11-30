import argparse
import json
import unittest

import profile_load


class SizeTests(unittest.TestCase):
    def test_reads_a_size_by_its_unit(self):
        self.assertEqual(profile_load.size("512M"), 512 << 20)
        self.assertEqual(profile_load.size("2g"), 2 << 30)
        self.assertEqual(profile_load.size("4096"), 4096)

    def test_refuses_text_that_names_no_size(self):
        with self.assertRaises(argparse.ArgumentTypeError):
            profile_load.size("lots")


class SummaryTests(unittest.TestCase):
    def test_takes_the_nearest_rank_percentiles_and_the_max(self):
        values = [float(value) for value in range(100, 0, -1)]
        self.assertEqual(profile_load.summary(values),
                         {"p50": 50.0, "p95": 95.0, "p99": 99.0, "max": 100.0})

    def test_a_single_value_is_every_percentile(self):
        self.assertEqual(profile_load.summary([7.0]),
                         {"p50": 7.0, "p95": 7.0, "p99": 7.0, "max": 7.0})


class WhereTimeWentTests(unittest.TestCase):
    def test_sums_each_kind_over_the_slow_units(self):
        record = [{"kinds": [{"kind": "store_run", "ms": 80.0},
                             {"kind": "gate_wait", "ms": 20.0}]},
                  {"kinds": [{"kind": "store_run", "ms": 15.5}]}]
        kinds, count = profile_load.where_time_went(record)
        self.assertEqual(dict(kinds), {"store_run": 95.5, "gate_wait": 20.0})
        self.assertEqual(count, 2)


class HookEventTests(unittest.TestCase):
    def test_names_the_bash_call_in_the_workspace(self):
        event = json.loads(profile_load.hook_event("PreToolUse", {"path": "/w"}, "call-3"))
        self.assertEqual((event["hook_event_name"], event["tool_name"], event["tool_use_id"],
                          event["cwd"]), ("PreToolUse", "Bash", "call-3", "/w"))


if __name__ == "__main__":
    unittest.main()
