import tempfile
import unittest
from pathlib import Path

from measure_pressure import (LOADS, SCENARIOS, Progress, completed, console, counters, drive,
                              pressure, until)


class MeasurePressure(unittest.TestCase):
    def test_pressure_reads_both_lines_and_a_missing_file_as_none(self):
        with tempfile.TemporaryDirectory() as made:
            path = Path(made) / "memory"
            self.assertIsNone(pressure(path))
            path.write_text("some avg10=1.50 avg60=0.20 total=30\n"
                            "full avg10=0.50 avg60=0.10 total=9\n")
            read = pressure(path)
        self.assertEqual(read["some"], {"avg10": 1.5, "avg60": 0.2, "total": 30})
        self.assertEqual(read["full"]["avg10"], 0.5)

    def test_counters_keep_only_the_names_asked_for(self):
        text = "pswpin 3\npswpout 4\n"
        self.assertEqual(counters(text), {"pswpin": 3, "pswpout": 4})
        self.assertEqual(counters(text, ("pswpin",)), {"pswpin": 3})

    def test_progress_counts_each_slot_apart(self):
        progress = Progress()
        progress.add(1, 5)
        progress.add(1, 2)
        self.assertEqual([progress.read(0), progress.read(1)], [0, 7])

    def test_a_drive_is_throttled_only_at_a_rate(self):
        self.assertIn("throttling.bps-total=2097152", drive("swap", 2)[1])
        self.assertNotIn("throttling", drive("swap")[1])

    def test_a_recording_that_lost_a_load_did_not_complete(self):
        done, reading = '{"done": true}', '{"at": 1}'
        self.assertTrue(completed([reading, done]))
        for lines in ([], [reading], [reading, '{"at": 2, "mach'], [reading, '{"error": "MemoryError()"}', done]):
            self.assertFalse(completed(lines), lines)

    def test_a_wait_that_expires_measures_nothing(self):
        self.assertLess(until(lambda: True), 1)
        with self.assertRaises(TimeoutError):
            until(lambda: False, seconds=0.05)

    def test_a_console_keeps_what_a_hung_guest_printed(self):
        self.assertEqual(console(["sh", "-c", "echo up; exec sleep 30"], seconds=0.5), "up\n")

    def test_every_scenario_names_its_load(self):
        for name, scenario in SCENARIOS.items():
            timed = name.startswith(("overlap", "response"))
            self.assertTrue(timed or scenario.get("load", name) in LOADS, name)


if __name__ == "__main__":
    unittest.main()
