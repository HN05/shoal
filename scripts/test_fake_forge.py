import json
import shutil
import ssl
import tempfile
import unittest
import urllib.error
import urllib.request
from pathlib import Path

import fake_forge


@unittest.skipUnless(shutil.which("openssl"), "needs openssl")
class ServingTests(unittest.TestCase):
    def test_confirms_a_list_the_reader_already_has(self):
        with (tempfile.TemporaryDirectory() as directory,
              fake_forge.serving(Path(directory) / "forge") as (server, authority)):
            context = ssl.create_default_context(cafile=authority)
            url = f"https://{server.host}/api/v1/repos/demo/project/issues?page=1"

            def read(address, **headers):
                request = urllib.request.Request(address, headers=headers)
                with urllib.request.urlopen(request, context=context) as response:
                    return json.load(response), response.headers["ETag"]
            items, etag = read(url)
            self.assertEqual(len(items), fake_forge.ITEMS)
            self.assertNotEqual(items, read(url.replace("page=1", "page=2"))[0])
            with self.assertRaises(urllib.error.HTTPError) as confirmed:
                read(url, **{"If-None-Match": etag})
            self.assertEqual(confirmed.exception.code, 304)
            confirmed.exception.close()
            self.assertEqual((server.served, server.confirmed), (2, 1))


if __name__ == "__main__":
    unittest.main()
