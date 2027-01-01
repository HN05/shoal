import struct
import unittest

import profile_pages

START = 0x22b58c00000
SLICE = profile_pages.SLICE
PAGES = START + 0x1000
META = START + 0x8000


class FakeMemory:
    """One arena of 512 slices, whose first is its own."""

    def __init__(self):
        self.data = bytearray(512 * SLICE)
        self.write(START, profile_pages.ARENA.pack(
            *[0] * 5, 512, 1, 0, 0, *[0] * 9, META, PAGES))
        self.write(PAGES, struct.pack("<Q", 1))

    def write(self, at, data):
        self.data[at - START:at - START + len(data)] = data

    def read(self, at, size):
        if not START <= at <= START + len(self.data) - size:
            raise profile_pages.Unreadable("outside the arena")
        return bytes(self.data[at - START:at - START + size])

    def add_page(self, index, used, deferred=0, owner=0x7000, slice_index=None):
        start = START + index * SLICE
        field = PAGES + profile_pages.BITMAP_FIELDS_AT + index // 64 * 8
        bits, = struct.unpack("<Q", self.read(field, 8))
        self.write(field, struct.pack("<Q", bits | 1 << index % 64))
        self.write(META + index * profile_pages.PAGE_META, profile_pages.PAGE.pack(
            owner | 1, 0, used, 64, 64, 0, 0, 0, deferred and start | 1, 1024, start,
            0, 0, 0, 0, 0, START, index if slice_index is None else slice_index, 1,
            profile_pages.MEMKIND_ARENA))
        for block in range(deferred):
            following = start + (block + 1) * 1024 if block + 1 < deferred else 0
            self.write(start + block * 1024, struct.pack("<Q", following))


class PagesTests(unittest.TestCase):
    def setUp(self):
        self.memory = FakeMemory()

    def page(self, index):
        return profile_pages.Page(self.memory, profile_pages.Arena(self.memory, START), index)

    def test_finds_the_active_pages_of_an_arena(self):
        for index in (1, 63, 64, 511):
            self.memory.add_page(index, used=1)
        arena = profile_pages.Arena(self.memory, START)
        self.assertEqual(list(arena.active(self.memory)), [1, 63, 64, 511])

    def test_reads_a_page_without_the_flags_of_its_owner(self):
        self.memory.add_page(3, used=5)
        page = self.page(3)
        self.assertEqual((page.owner, page.used, page.block_size, page.slices),
                         (0x7000, 5, 1024, 1))

    def test_counts_the_blocks_other_threads_freed(self):
        self.memory.add_page(3, used=5, deferred=3)
        self.memory.add_page(4, used=5)
        self.assertEqual(self.page(3).deferred(self.memory), 3)
        self.assertEqual(self.page(4).deferred(self.memory), 0)

    def test_refuses_a_page_that_names_another_slice(self):
        self.memory.add_page(3, used=5, slice_index=9)
        with self.assertRaises(profile_pages.Unreadable):
            self.page(3)

    def test_refuses_memory_that_is_no_arena(self):
        self.memory.write(START, bytes(profile_pages.ARENA.size))
        with self.assertRaises(profile_pages.Unreadable):
            profile_pages.Arena(self.memory, START)


class OccupancyTests(unittest.TestCase):
    def test_splits_resident_bytes_by_whether_a_block_is_used(self):
        self.assertEqual(profile_pages.occupancy(65536, 3, 1, 1024),
                         {"active_pages": 65536, "occupied": 3072, "deferred_frees": 1024,
                          "unused_on_partial": 62464})
        self.assertEqual(profile_pages.occupancy(4096, 0, 0, 1024),
                         {"active_pages": 4096, "occupied": 0, "deferred_frees": 0,
                          "unused_on_empty": 4096})

    def test_blocks_occupy_no_more_than_is_resident(self):
        found = profile_pages.occupancy(4096, 64, 0, 1024)
        self.assertEqual((found["occupied"], found["unused_on_partial"]), (4096, 0))


class ShownTests(unittest.TestCase):
    def test_says_how_many_pages_the_sample_skipped(self):
        found = {"threads": 5, "heaps": 4, "rss": 3 << 20}
        self.assertIn("rss=3.0 ", profile_pages.shown(found))
        self.assertIn("inconsistent_pages=0", profile_pages.shown(found))
        self.assertIn("inconsistent_pages=7", profile_pages.shown({**found, "inconsistent_pages": 7}))


if __name__ == "__main__":
    unittest.main()
