import unittest

import profile_slow


def unit(subject, total, ended=0, steps=(), **kinds):
    return {"kind": "pass", "subject": subject, "ended": ended, "total_ms": total,
            "kinds": [{"kind": kind, "ms": ms} for kind, ms in kinds.items()],
            "steps": [{"kind": kind, "source": source, "ms": ms} for kind, source, ms in steps]}


class UnexplainedTests(unittest.TestCase):
    def test_leaves_what_no_step_accounts_for(self):
        self.assertEqual(profile_slow.unexplained(
            unit("queue", 200.0, store_queue=20.0, store_run=30.0)), 150.0)

    def test_holding_a_gate_explains_nothing(self):
        self.assertEqual(profile_slow.unexplained(
            unit("sync", 100.0, gate_hold=90.0, subprocess=80.0)), 20.0)

    def test_steps_that_ran_side_by_side_leave_nothing(self):
        self.assertEqual(profile_slow.unexplained(unit("sync", 100.0, subprocess=300.0)), 0.0)


class GroupTests(unittest.TestCase):
    def test_puts_the_costliest_work_first(self):
        found = profile_slow.groups([unit("a", 150.0), unit("b", 200.0), unit("a", 150.0)])
        self.assertEqual([(key[1], group["units"], group["total"]) for key, group in found],
                         [("a", 2, 300.0), ("b", 1, 200.0)])

    def test_sums_the_steps_of_one_kind_by_source(self):
        record = [unit("a", 1.0, steps=[("store_run", "x.rs:1", 5.0), ("gate_hold", "git", 9.0)]),
                  unit("b", 1.0, steps=[("store_run", "x.rs:1", 7.0)])]
        self.assertEqual(profile_slow.steps(record, "store_run"), [("x.rs:1", [2, 12.0])])


class ReportTests(unittest.TestCase):
    def test_shows_each_group_with_its_unexplained_time(self):
        lines = profile_slow.report([unit("queue", 200.0, ended=5, store_run=50.0),
                                     unit("queue", 100.0, ended=65)], top=5)
        self.assertEqual(lines[0], "2 slow units over 60 s")
        self.assertEqual(lines[3].split(), ["2", "300", "150", "250", "pass", "queue"])
        self.assertEqual(lines[4].strip(), "store_run 50")


if __name__ == "__main__":
    unittest.main()
