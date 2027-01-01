import argparse
import unittest
from types import SimpleNamespace

import profile_load
import profile_retention


def target(spaces):
    found = profile_retention.Target.__new__(profile_retention.Target)
    found.spaces = spaces
    return found


def reply(fields):
    """`fields` behind the one-byte map header the daemon writes."""
    packed = b"".join(profile_load.pack(part) for field in fields.items() for part in field)
    return bytes([0x80 | len(fields)]) + packed


class WorkloadTests(unittest.TestCase):
    def names(self, numbers):
        return [next(iter(target([1, 2]).mix(number))) for number in numbers]

    def test_every_run_sends_the_same_requests(self):
        self.assertEqual(self.names(range(8)), self.names(range(8, 16)))
        self.assertEqual(self.names(range(16)).count("set_progress"), 2)

    def test_moves_on_to_the_next_space_after_each_round(self):
        chosen = [target([4, 7]).mix(number)["view_overview"]["selector"] for number in (1, 9, 17)]
        self.assertEqual(chosen, ["s4", "s7", "s4"])


class AnswerTests(unittest.TestCase):
    def request(self, body):
        found = target([1])
        found.name = "base"
        found.answer = lambda _: reply({"protocol": 1, "id": 1, **body})
        return found.request({"show_thread": {}})

    def test_stops_at_any_refusal(self):
        for code in ("operation_failed", "not_found", "scope_denied"):
            with self.assertRaisesRegex(SystemExit, f"base refused show_thread.*{code}"):
                self.request({"type": "error", "data": {"code": code, "message": "no"}})

    def test_times_an_answer(self):
        self.assertGreaterEqual(self.request({"type": "ok"}), 0)


class PhaseTests(unittest.TestCase):
    def names(self, rate):
        options = SimpleNamespace(rate=rate)
        return [name for name, _ in profile_retention.phases(options, iter(()))]

    def test_the_control_sends_nothing_after_the_burst(self):
        self.assertEqual(self.names(10), ["burst", "light", "quiet"])
        self.assertEqual(self.names(0), ["burst", "no traffic", "quiet"])


class BuildArgumentTests(unittest.TestCase):
    def test_reads_the_name_binary_and_environment(self):
        name, path, environment = profile_retention.build_argument(f"base={__file__},A=1,B=x=y")
        self.assertEqual((name, path.name, environment),
                         ("base", "test_profile_retention.py", {"A": "1", "B": "x=y"}))

    def test_refuses_a_missing_binary(self):
        for text in ("base=/missing", "/missing", "base"):
            with self.assertRaises(argparse.ArgumentTypeError):
                profile_retention.build_argument(text)


if __name__ == "__main__":
    unittest.main()
