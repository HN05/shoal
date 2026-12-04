import unittest

import profile_memory

SMAPS = """\
00400000-00500000 r-xp 00000000 fd:00 123 /usr/bin/shoal
Size:               1024 kB
Rss:                 900 kB
22b58c00000-22b98c00000 rw-p 00000000 00:00 0
Size:            1048576 kB
Rss:               60000 kB
7c0cc0030000-7c0cc0040000 rw-p 00000000 00:00 0
Rss:                  64 kB
7c0cc0050000-7c0cc0070000 rw-p 00000000 00:00 0
Rss:                 128 kB
7c0cc0071000-7c0cc0072000 rw-p 00000000 00:00 0
Rss:                   4 kB
7c0cb9ddf000-7c0cba5f0000 rw-p 00000000 00:00 0
Rss:                 112 kB
7c0cb9ddd000-7c0cb9ddf000 ---p 00000000 00:00 0
Rss:                   0 kB
"""


class ParseSmapsTests(unittest.TestCase):
    def test_reads_each_mapping_with_its_resident_size(self):
        mappings = profile_memory.parse_smaps(SMAPS)
        self.assertEqual([(m.start, m.size, m.perms, m.name, m.rss_kib) for m in mappings[:2]], [
            (0x400000, 0x100000, "r-xp", "/usr/bin/shoal", 900),
            (0x22b58c00000, 1 << 30, "rw-p", "", 60000),
        ])
        self.assertEqual(len(mappings), 7)


class RegionTests(unittest.TestCase):
    def test_sorts_mappings_into_regions(self):
        regions = [profile_memory.region(m) for m in profile_memory.parse_smaps(SMAPS)]
        self.assertEqual(regions, ["files", "arenas", "slabs", "slabs", "anonymous", "stacks",
                                   "anonymous"])

    def test_breakdown_sums_each_region_in_order(self):
        rows = profile_memory.breakdown(profile_memory.parse_smaps(SMAPS))
        self.assertEqual(rows, [("arenas", 60000, 1), ("slabs", 192, 2), ("stacks", 112, 1),
                                ("files", 900, 1), ("anonymous", 4, 2)])

    def test_counts_named_anonymous_mappings_by_their_shape_or_name(self):
        mappings = profile_memory.parse_smaps(
            "22b58c00000-22b98c00000 rw-p 00000000 00:00 0 [anon:mimalloc]\n"
            "7c0cc0030000-7c0cc0040000 rw-p 00000000 00:00 0 [anon:mimalloc]\n"
            "05bdc000-05c00000 rw-p 00000000 00:00 0 [heap]\n"
            "7ffe41b94000-7ffe41c45000 rw-p 00000000 00:00 0 [stack]\n")
        self.assertEqual([profile_memory.region(m) for m in mappings],
                         ["arenas", "slabs", "anonymous", "stacks"])
        self.assertTrue(all(m.anonymous for m in mappings))


class OpenersTests(unittest.TestCase):
    def test_counts_objects_by_their_opening_key_path(self):
        data = (b'\x00{"release":"0.26.1","items":[]}\x00{"admin":{"from":"mode"}}'
                b'{"release":"0.26.0"}{"Name":1}')
        self.assertEqual(profile_memory.openers(data), {"release": 2, "admin.from": 1})

    def test_counts_only_objects_that_open_before_the_end(self):
        data = b'{"kind":1}' + b'\x00' * 10 + b'{"name":2}'
        self.assertEqual(profile_memory.openers(data, end=12), {"kind": 1})


if __name__ == "__main__":
    unittest.main()
