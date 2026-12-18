import copy
import unittest

import check_rpc_contract as check


def document(version="0.2"):
    return {
        "openrpc": "1.4.0",
        "info": {"title": "Shoal", "version": version, "description": "Shoal's public API."},
        "methods": [
            {
                "name": "shoal/threads/post",
                "description": "Post in a thread.",
                "params": [
                    {"name": "thread", "schema": {"type": "string"}, "required": True},
                    {"name": "text", "description": "What to post.", "schema": {"type": "string"},
                     "required": True},
                ],
                "result": {"name": "result", "schema": {"$ref": "#/components/schemas/Thread"}},
                "x-shoal-client": "shoal_client::threads::post",
                "x-shoal-effect": "write",
            },
        ],
        "components": {"schemas": {
            "Thread": {
                "type": "object",
                "required": ["number", "description"],
                "properties": {
                    "number": {"type": "string", "description": "The thread's selector."},
                    "description": {"type": "string"},
                    "kind": {"$ref": "#/components/schemas/ThreadKind"},
                },
            },
            "ThreadKind": {"type": "string", "enum": ["question", "request"]},
            "Unused": {"type": "string"},
        }},
        "x-shoal-notifications": [],
        "x-shoal-failure": {"code": 1, "data": {"type": "object"}},
    }


def changed(version, change):
    head = document(version)
    change(head)
    return head


class ContractTests(unittest.TestCase):
    def test_an_unchanged_contract_passes_at_the_same_version(self):
        def describe_otherwise(head):
            head["methods"][0]["description"] = "Post text in a thread."
            head["components"]["schemas"]["Thread"]["properties"]["number"]["description"] = "Its selector."
            head["methods"][0]["x-shoal-client"] = "shoal_client::threads::send"
            head["components"]["schemas"]["Thread"]["required"].reverse()
            head["methods"][0]["params"].reverse()
            head["components"]["schemas"]["Unused"] = {"type": "integer"}

        self.assertEqual(check.changes(document(), changed("0.2", describe_otherwise)), [])
        self.assertIsNone(check.problem(document(), document(), changed("0.2", describe_otherwise)))

    def test_a_change_without_a_bump_fails_naming_the_change_and_the_next_version(self):
        def add_a_kind(head):
            head["components"]["schemas"]["ThreadKind"]["enum"].append("review")

        message = check.problem(document(), document(), changed("0.2", add_a_kind))

        self.assertIn("Changed: schema ThreadKind.", message)
        self.assertIn('"0.3"', message)

    def test_a_branch_behind_a_base_that_changed_the_contract_passes_unchanged(self):
        def add_a_kind(head):
            head["components"]["schemas"]["ThreadKind"]["enum"].append("review")

        self.assertIsNone(check.problem(document(), changed("0.3", add_a_kind), document()))

    def test_a_change_needs_a_version_above_the_base_that_raised_it_meanwhile(self):
        def add_a_kind(head):
            head["components"]["schemas"]["ThreadKind"]["enum"].append("review")

        def add_a_method(head):
            method = copy.deepcopy(head["methods"][0])
            method["name"] = "shoal/threads/show"
            head["methods"].append(method)

        message = check.problem(document(), changed("0.3", add_a_kind), changed("0.3", add_a_method))

        self.assertIn("Rebase onto the base, which raised it to 0.3, and raise", message)
        self.assertIn('"0.4"', message)
        self.assertIsNone(check.problem(document(), changed("0.3", add_a_kind), changed("0.4", add_a_method)))

    def test_an_added_method_needs_a_bump(self):
        def add_a_method(head):
            method = copy.deepcopy(head["methods"][0])
            method["name"] = "shoal/threads/show"
            head["methods"].append(method)

        self.assertEqual(check.changes(document(), changed("0.2", add_a_method)),
                         ["method shoal/threads/show"])
        self.assertIsNotNone(check.problem(document(), document(), changed("0.2", add_a_method)))

    def test_a_field_named_description_belongs_to_the_contract(self):
        def drop_the_field(head):
            del head["components"]["schemas"]["Thread"]["properties"]["description"]

        self.assertEqual(check.changes(document(), changed("0.2", drop_the_field)), ["schema Thread"])

    def test_a_change_with_a_higher_minor_version_passes(self):
        def add_a_kind(head):
            head["components"]["schemas"]["ThreadKind"]["enum"].append("review")

        self.assertIsNone(check.problem(document(), document(), changed("0.3", add_a_kind)))

    def test_versions_compare_by_number(self):
        def add_a_kind(head):
            head["components"]["schemas"]["ThreadKind"]["enum"].append("review")

        self.assertIsNone(check.problem(document("0.9"), document("0.9"), changed("0.10", add_a_kind)))
        self.assertIsNotNone(check.problem(document("0.10"), document("0.10"), changed("0.9", add_a_kind)))


if __name__ == "__main__":
    unittest.main()
