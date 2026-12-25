import unittest

from spec_report import report


class SpecReportTests(unittest.TestCase):
    def test_each_spec_starts_with_its_marker_and_the_failed_ones_come_last(self):
        results = {"a.qnt": (False, "a fails"), "b.qnt": (True, "b passes"),
                   "c.qnt": (False, "c fails"), "d.qnt": (True, "d passes")}
        self.assertEqual(report(results).splitlines(), [
            "==> b.qnt", "b passes", "==> d.qnt", "d passes",
            "==> a.qnt", "a fails", "==> c.qnt", "c fails"])


if __name__ == "__main__":
    unittest.main()
