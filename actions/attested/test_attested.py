import unittest

import attested


def status(context, state, field="state"):
    return {"context": context, field: state}


class Attested(unittest.TestCase):
    def test_only_a_successful_status_of_the_checks_context_attests(self):
        self.assertTrue(attested.attested([status("shoal/attest/test", "success")], "test"))
        self.assertTrue(attested.attested(
            [status("shoal/attest/test", "success", field="status")], "test"))
        self.assertFalse(attested.attested([status("shoal/attest/test", "pending")], "test"))
        self.assertFalse(attested.attested([status("shoal/attest/lint", "success")], "test"))
        self.assertFalse(attested.attested([status("test", "success")], "test"))


class Clock:
    """A clock that only the waits it is given move."""

    def __init__(self):
        self.now = 0.0

    def __call__(self):
        return self.now

    def sleep(self, seconds):
        self.now += seconds


class WaitFor(unittest.TestCase):
    def wait(self, reads, wait):
        clock = Clock()
        reads = iter(reads)

        def read():
            result = next(reads)
            if isinstance(result, Exception):
                raise result
            return result

        return attested.wait_for("test", read, wait, clock=clock, sleep=clock.sleep), clock.now

    def test_an_attestation_that_arrives_while_it_waits_ends_the_wait(self):
        found, waited = self.wait([[], OSError("unreachable"),
                                   [status("shoal/attest/test", "success")]], 45)
        self.assertEqual((found, waited), (True, 2 * attested.POLL_SECONDS))

    def test_without_an_attestation_the_wait_ends_after_a_last_read(self):
        found, waited = self.wait([[]] * 4, 12)
        self.assertEqual((found, waited), (False, 12))


if __name__ == "__main__":
    unittest.main()
