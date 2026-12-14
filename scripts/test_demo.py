import json
import unittest
from unittest.mock import Mock, patch

import demo


class DemoTests(unittest.TestCase):
    def test_session_cache_question_uses_the_opened_thread_selector(self):
        samples = demo.ROOT / "crates/shoal-cli/tests/pins/output/thread/open.samples.json"
        thread = json.loads(samples.read_text())[0]
        with patch.object(demo, "in_workspace") as run:
            run.return_value.stdout = json.dumps(thread)
            demo.ask_about_session_cache(Mock(), "3")

        _, _, question = run.call_args.args
        self.assertEqual(question[:2], ["send", thread["selector"]])


if __name__ == "__main__":
    unittest.main()
