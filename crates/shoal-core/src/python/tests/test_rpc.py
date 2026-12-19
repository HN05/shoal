"""The generated `shoal.rpc` bindings read and write their types on the
oldest Python the package supports."""
import os
import sys
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))

from shoal import rpc  # noqa: E402
from shoal.rpc import _codec, types  # noqa: E402


class CodecTests(unittest.TestCase):
    def test_a_tagged_update_decodes_to_its_member(self):
        params = {"subscription": "1", "update": {"kind": "removed", "key": {"kind": "thread", "id": "a"}}}

        update = _codec.decode(types.SubscriptionUpdate, params).update

        self.assertIsInstance(update, types.UpdateRemoved)
        self.assertEqual(update.key.kind, types.RecordKind.THREAD)

    def test_64_bit_integers_travel_as_exact_decimal_strings(self):
        entity = _codec.decode(types.Entity, {"kind": "alert", "number": "9007199254740993"})

        self.assertEqual(entity.number, 2**53 + 1)
        self.assertEqual(_codec.encode(types.Entity, entity), {"kind": "alert", "number": "9007199254740993"})

    def test_a_call_leaves_absent_params_out(self):
        sent = []

        def request(method, params, write):
            sent.append((method, params, write))
            return {"threads": [], "omitted": 0}

        rpc.install(request)
        listing = rpc.threads.list(space="s1")

        self.assertEqual(sent, [("shoal/threads/list", {"space": "s1"}, False)])
        self.assertEqual(listing.threads, [])


if __name__ == "__main__":
    unittest.main()
