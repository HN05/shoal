import unittest

from test_affected_packages import package
from wasm_packages import wasm_packages


def marked(name, value=True):
    marked = package(name, f"crates/{name}")
    marked["metadata"] = {"shoal": {"wasm32": value}}
    return marked


PACKAGES = [marked("quay-core"), marked("parser"), marked("odd", "yes"), package("daemon", "crates/daemon")]
METADATA = {
    "workspace_members": [package["id"] for package in PACKAGES],
    "packages": PACKAGES + [marked("vendored")],
}


class WasmPackagesTests(unittest.TestCase):
    def test_lists_the_members_marked_true(self):
        self.assertEqual(wasm_packages(METADATA), ["parser", "quay-core"])

    def test_limits_the_list_to_the_given_packages(self):
        self.assertEqual(wasm_packages(METADATA, ["quay-core", "daemon"]), ["quay-core"])
        self.assertEqual(wasm_packages(METADATA, []), [])


if __name__ == "__main__":
    unittest.main()
