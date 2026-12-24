import unittest

from measure_pause import MIB, compressor, swapped

VM_STAT = """Mach Virtual Memory Statistics: (page size of {page} bytes)
Pages free:                               12345.
Pages stored in compressor:              400000.
Pages occupied by compressor:              1024.
"""


class MeasurePause(unittest.TestCase):
    def test_the_compressor_takes_its_occupied_pages_at_the_printed_page_size(self):
        self.assertEqual(compressor(VM_STAT.format(page=16384)), 16 * MIB)
        self.assertEqual(compressor(VM_STAT.format(page=4096)), 4 * MIB)
        with self.assertRaises(ValueError):
            compressor("Pages free: 1.")

    def test_swap_counts_what_is_used(self):
        usage = "total = 4096.00M  used = 2587.50M  free = 1508.50M  (encrypted)"
        self.assertEqual(swapped(usage), int(2587.5 * MIB))
        with self.assertRaises(ValueError):
            swapped("total = 0.00M")


if __name__ == "__main__":
    unittest.main()
