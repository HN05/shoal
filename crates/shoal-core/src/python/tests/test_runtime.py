"""The runtime builds each command line and maps what `shoal` prints and how
it exits to a value or an exception, against a stub `shoal`."""
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

PYTHON = Path(__file__).resolve().parents[1]
PINS = PYTHON.parents[2] / "shoal-cli" / "tests" / "pins"
sys.path.insert(0, str(PYTHON))

import shoal  # noqa: E402
from shoal import _runtime  # noqa: E402

STUB = """#!{python}
import json, os, signal, sys
if sys.argv[1:] == ["--version"]:
    print("shoal 9.9.9")
    sys.exit(0)
with open(os.environ["STUB_ARGV"], "w") as argv:
    json.dump(sys.argv[1:], argv)
with open(os.environ["STUB_ARGV"] + ".stdin", "w") as stdin:
    stdin.write(sys.stdin.read())
if "STUB_WAIT" in os.environ:
    signal.alarm(60)
    with open(os.environ["STUB_ARGV"] + ".pid", "w") as pid:
        pid.write(str(os.getpid()))
    sys.stderr.write("x" * 1024 * 1024)
    sys.stdout.write(os.environ["STUB_STDOUT"])
    sys.stdout.flush()
    signal.pause()
sys.stdout.write(os.environ.get("STUB_STDOUT", ""))
sys.stderr.write(os.environ.get("STUB_STDERR", ""))
sys.exit(int(os.environ.get("STUB_STATUS", "0")))
"""


def sample(name, index=0):
    return json.loads((PINS / f"{name}.samples.json").read_text())[index]


class Encoding(unittest.TestCase):
    def test_flags_encode_their_values(self):
        self.assertEqual(_runtime.switch("--all", True), ["--all"])
        self.assertEqual(_runtime.switch("--all", False), [])
        self.assertEqual(_runtime.count("-v", 2), ["-v", "-v"])
        self.assertEqual(_runtime.value("--pr", 12), ["--pr=12"])
        self.assertEqual(_runtime.value("--pr", None), [])
        self.assertEqual(_runtime.value("--label", ["a", "b"]), ["--label=a", "--label=b"])
        self.assertEqual(_runtime.value("--body-file", Path("/tmp/x")), ["--body-file=/tmp/x"])
        self.assertEqual(_runtime.optional_value("--machine", True), ["--machine"])
        self.assertEqual(_runtime.optional_value("--machine", "m1"), ["--machine=m1"])
        self.assertEqual(_runtime.optional_value("--machine", False), [])
        self.assertEqual(_runtime.values("--line", ("a:1", "b"), 2), ["--line", "a:1", "b"])
        self.assertEqual(_runtime.values("--line", [("a:1", "b"), ("c:2", "d")], 2),
                         ["--line", "a:1", "b", "--line", "c:2", "d"])
        self.assertEqual(_runtime.delimited("--edits", [12, 14], ","), ["--edits=12,14"])

    def test_a_tuple_of_another_arity_is_refused(self):
        with self.assertRaises(ValueError):
            _runtime.values("--line", ("a:1",), 2)

    def test_a_bool_is_no_value(self):
        with self.assertRaises(TypeError):
            _runtime.value("--pr", True)


class Calls(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.directory = Path(directory.name)
        stub = self.directory / "shoal"
        stub.write_text(STUB.format(python=sys.executable))
        stub.chmod(0o755)
        self.argv_file = self.directory / "argv.json"
        path = f"{self.directory}{os.pathsep}{os.environ.get('PATH', '')}"
        patched = mock.patch.dict(os.environ, {"PATH": path, "STUB_ARGV": str(self.argv_file)})
        patched.start()
        self.addCleanup(patched.stop)

    def prints(self, stdout="", stderr="", status=0):
        os.environ["STUB_STDOUT"] = stdout
        os.environ["STUB_STDERR"] = stderr
        os.environ["STUB_STATUS"] = str(status)

    def argv(self):
        return json.loads(self.argv_file.read_text())

    def read_stdin(self):
        return Path(f"{self.argv_file}.stdin").read_text()

    def test_a_command_runs_with_json_and_its_flags(self):
        self.prints(json.dumps([]))
        self.assertEqual(shoal.ci.ls(pr=12, branch="main"), [])
        self.assertEqual(self.argv(), ["ci", "ls", "--branch=main", "--pr=12", "--json"])

    def test_positionals_follow_a_separator(self):
        self.prints(json.dumps(sample("output/forge/api")))
        _runtime.call("forge api", [], ["repos/{owner}/{repo}/pulls/12", None])
        self.assertEqual(self.argv(), ["forge", "api", "--json", "--",
                                       "repos/{owner}/{repo}/pulls/12"])

    def test_trailing_values_follow_the_positionals(self):
        self.prints(json.dumps(sample("output/run")))
        _runtime.call("run", [], ["test"], trailing=["-p", "api"], separated=False)
        self.assertEqual(self.argv(), ["run", "--json", "test", "--", "-p", "api"])

    def test_a_value_like_a_flag_needs_the_separator(self):
        with self.assertRaises(ValueError):
            _runtime.call("run", [], ["-x"], separated=False)

    def test_a_passthrough_returns_what_the_command_printed(self):
        self.prints("ok\n", "", status=3)
        passed = shoal.run("test")
        self.assertEqual(self.argv(), ["run", "--json", "test"])
        self.assertEqual(passed, shoal.Passed(3, b"ok\n", b""))

    def test_a_passthrough_raises_shoals_own_failure(self):
        self.prints(stderr=json.dumps(sample("error")), status=1)
        with self.assertRaises(shoal.ShoalError):
            shoal.run("missing")

    def test_a_passthrough_raises_the_approval_it_waits_for(self):
        self.prints(json.dumps(sample("approval")), status=2)
        with self.assertRaises(shoal.ApprovalPending):
            shoal.run("test")

    def test_a_held_passthrough_raises_held(self):
        self.prints(json.dumps(sample("held")), status=0)
        with self.assertRaises(shoal.Held) as raised:
            shoal.run("test")
        self.assertEqual([each.name for each in raised.exception.held], ["desk"])

    def test_without_a_passthrough_the_command_reads_its_output(self):
        self.prints(json.dumps(sample("output/run")))
        self.assertIsInstance(shoal.run(), list)
        self.assertIsInstance(shoal.run(args=[]), list)

    def test_a_command_reads_the_stdin_it_is_given(self):
        self.prints(json.dumps(sample("output/progress")))
        shoal.progress(steps=True, stdin="- [ ] build\n")
        self.assertEqual(self.read_stdin(), "- [ ] build\n")

    def test_a_positional_after_a_missing_one_is_refused(self):
        with self.assertRaises(TypeError):
            _runtime.call("forge api", [], [None, "x"])

    def test_a_missing_positional_may_come_first_where_the_command_allows(self):
        self.prints(json.dumps(sample("output/branch/rename")))
        shoal.branch.rename("next")
        self.assertEqual(self.argv(), ["branch", "rename", "--json", "next"])

    def test_a_group_that_runs_is_callable(self):
        self.prints(json.dumps(sample("output/release")))
        shoal.release()
        self.assertEqual(self.argv(), ["release", "--json"])

    def test_the_output_reads_as_its_type(self):
        run = sample("output/ci/ls")
        self.prints(json.dumps(run))
        runs = shoal.ci.ls()
        self.assertEqual([each.url for each in runs], [each["url"] for each in run])

    def test_a_command_of_lines_returns_each(self):
        entries = [sample("output/log", 0), sample("output/log", 1)]
        self.prints("".join(json.dumps(entry) + "\n" for entry in entries))
        self.assertEqual(len(shoal.log()), 2)

    def waiting_child(self, line):
        self.prints(line + "\n")
        os.environ["STUB_WAIT"] = "1"

    def child_pid(self):
        return int(Path(f"{self.argv_file}.pid").read_text())

    def assert_reaped(self):
        with self.assertRaises(ChildProcessError):
            os.waitpid(self.child_pid(), os.WNOHANG)

    def test_closing_before_iteration_starts_no_child(self):
        entries = shoal.log(follow=True)
        entries.close()
        self.assertEqual(list(entries), [])
        self.assertFalse(self.argv_file.exists())

    def test_closing_a_live_log_reaps_the_child(self):
        entry = sample("output/log")
        self.waiting_child(json.dumps(entry))
        entries = shoal.log(follow=True, stdin="input")
        self.addCleanup(entries.close)
        self.assertEqual(next(entries).id, entry["id"])
        self.assertEqual(os.waitpid(self.child_pid(), os.WNOHANG), (0, 0))
        self.assertEqual(self.read_stdin(), "input")
        entries.close()
        self.assert_reaped()

    def test_break_reaps_the_child_even_if_the_caller_keeps_the_stream(self):
        alert = sample("output/alert/list")[0]
        self.waiting_child(json.dumps(alert))
        alerts = shoal.alert.list(follow=True, keep_unread=True)
        self.addCleanup(alerts.close)
        for entry in alerts:
            self.assertIsInstance(entry, shoal.types.Alert)
            self.assertEqual(entry.message, alert["message"])
            break
        else:
            self.fail("no alert")
        self.assertEqual(self.argv(), ["alert", "list", "--follow", "--keep-unread", "--json"])
        self.assert_reaped()

    def test_an_alert_listing_without_follow_returns_a_list(self):
        self.prints(json.dumps(sample("output/alert/list")))
        self.assertIsInstance(shoal.alert.list(follow=False)[0], shoal.types.Alert)
        self.assertEqual(self.argv(), ["alert", "list", "--json"])

    def test_follow_yields_each_entry_until_a_clean_exit(self):
        entries = [sample("output/log", index) for index in (0, 1)]
        self.prints("".join(json.dumps(entry) + "\n" for entry in entries))
        self.assertEqual([entry.id for entry in shoal.log(follow=True)],
                         [entry["id"] for entry in entries])

    def test_a_json_error_after_an_entry_raises_its_exception(self):
        error = {"error": {"code": "approval_denied", "message": "denied"}}
        self.prints(json.dumps(sample("output/log")) + "\n",
                    "warning\n" + json.dumps(error), status=1)
        entries = shoal.log(follow=True)
        self.assertIsInstance(next(entries), shoal.types.LogEntryEventCreated)
        with self.assertRaises(shoal.ApprovalDenied) as raised:
            next(entries)
        self.assertEqual(raised.exception.message, "denied")

    def test_a_failure_after_an_entry_reports_plain_stderr(self):
        self.prints(json.dumps(sample("output/log")) + "\n", "lost connection", status=1)
        entries = shoal.log(follow=True)
        next(entries)
        with self.assertRaises(shoal.ShoalError) as raised:
            next(entries)
        self.assertEqual(raised.exception.message, "lost connection")

    def test_a_failed_stream_without_json_reports_its_exit(self):
        self.prints(status=101)
        with self.assertRaises(shoal.ShoalError) as raised:
            next(shoal.log(follow=True))
        self.assertEqual(raised.exception.code, "command_failed")
        self.assertIn("101", raised.exception.message)

    def test_a_stream_raises_an_approval_with_its_request(self):
        approval = sample("approval")
        self.prints(json.dumps(approval), status=2)
        with self.assertRaises(shoal.ApprovalPending) as raised:
            next(shoal.log(follow=True))
        self.assertEqual(raised.exception.request.selector, approval["request"]["selector"])

    def test_a_held_stream_raises_held(self):
        self.prints(json.dumps(sample("held")))
        with self.assertRaises(shoal.Held):
            next(shoal.log(follow=True))

    def test_invalid_stream_output_reaps_the_child(self):
        for line in ["invalid JSON", "[]"]:
            with self.subTest(line=line):
                self.waiting_child(line)
                with self.assertRaises(shoal.OutputMismatch):
                    next(shoal.alert.list(follow=True))
                self.assert_reaped()

    def test_the_json_error_raises_its_code(self):
        self.prints(stderr="warning: slow\n" + json.dumps(sample("error")) + "\n", status=1)
        with self.assertRaises(shoal.ShoalError) as raised:
            shoal.ci.ls()
        self.assertEqual((raised.exception.code, raised.exception.message),
                         ("command_failed", "no space 7"))

    def test_a_denial_in_the_error_raises_approval_denied(self):
        error = {"error": {"code": "approval_denied", "message": "denied"}}
        self.prints(stderr=json.dumps(error), status=1)
        with self.assertRaises(shoal.ApprovalDenied):
            shoal.ci.ls()

    def test_a_pending_approval_raises_with_its_request(self):
        approval = sample("approval")
        self.assertEqual(approval["code"], "approval_pending")
        self.prints(json.dumps(approval), status=2)
        with self.assertRaises(shoal.ApprovalPending) as raised:
            shoal.ci.ls()
        self.assertEqual(raised.exception.request.selector, approval["request"]["selector"])

    def test_a_denied_approval_raises_approval_denied(self):
        denied = next(each for each in json.loads((PINS / "approval.samples.json").read_text())
                      if each.get("code") == "approval_denied")
        self.prints(json.dumps(denied), status=2)
        with self.assertRaises(shoal.ApprovalDenied) as raised:
            shoal.ci.ls()
        self.assertIsNotNone(raised.exception.request)

    def test_a_held_request_raises_held(self):
        self.prints(json.dumps(sample("held")), status=0)
        with self.assertRaises(shoal.Held) as raised:
            shoal.ci.ls()
        self.assertEqual([each.name for each in raised.exception.held], ["desk"])

    def test_output_beside_a_failing_status_still_reads(self):
        conflicts = sample("output/conflicts")
        self.prints(json.dumps(conflicts), status=1)
        self.assertIsNotNone(shoal.conflicts())

    def test_a_failure_without_json_raises_its_stderr(self):
        self.prints(stderr="thread 'main' panicked", status=101)
        with self.assertRaises(shoal.ShoalError) as raised:
            shoal.ci.ls()
        self.assertEqual(raised.exception.code, "command_failed")
        self.assertIn("panicked", raised.exception.message)

    def test_another_shape_names_both_releases(self):
        self.prints(json.dumps([{"url": 5}]))
        with self.assertRaises(shoal.OutputMismatch) as raised:
            shoal.ci.ls()
        message = raised.exception.message
        self.assertIn("$[0].url", message)
        self.assertIn("shoal 9.9.9", message)

    def test_an_unknown_field_is_another_shape(self):
        run = dict(sample("output/ci/ls")[0], surprise=True)
        self.prints(json.dumps([run]))
        with self.assertRaises(shoal.OutputMismatch) as raised:
            shoal.ci.ls()
        self.assertIn("surprise", raised.exception.message)


if __name__ == "__main__":
    unittest.main()
