"""The session runtime against a scripted `shoal rpc`. Arguments: the
directory to import `shoal` from and the scripted server."""
import os
import signal
import stat
import sys
import tempfile
import time
import traceback

sys.path[:0] = [sys.argv[1]]

from shoal import rpc  # noqa: E402
from shoal.rpc import _runtime, _session, types  # noqa: E402
from shoal.rpc.types import FailureCode, Topic  # noqa: E402

SERVER = os.path.abspath(sys.argv[2])


class Scripted:
    """A session of the scripted server, with the log of what it received."""

    def __init__(self, **variables):
        self.directory = tempfile.mkdtemp()
        self.log = os.path.join(self.directory, "log")
        open(self.log, "w").close()
        env = dict(os.environ, SCRIPTED_LOG=self.log, **variables)
        self.session = rpc.Session([sys.executable, SERVER], env=env)

    def received(self):
        with open(self.log) as file:
            return [line.split() for line in file]

    def methods(self):
        return [method for _, method in self.received()]

    def wait_for(self, method):
        deadline = time.monotonic() + 30
        while method not in self.methods():
            assert time.monotonic() < deadline, (method, self.received())
            time.sleep(0.01)


def test_one_process_answers_every_call_after_initializing():
    scripted = Scripted()
    with scripted.session as session:
        first = session.request("test/echo", {"n": 1})
        second = session.request("test/echo", {"n": 2})
        assert first["pid"] == second["pid"], (first, second)
        assert second["params"] == {"n": 2}, second
        assert session.initialized.protocol == rpc.PROTOCOL, session.initialized
    assert scripted.methods() == ["shoal/initialize", "test/echo", "test/echo"], scripted.received()


def test_another_protocol_fails_with_both_versions():
    scripted = Scripted(SCRIPTED_PROTOCOL="0.0")
    try:
        scripted.session.request("test/echo", {})
    except rpc.RpcError as error:
        assert error.code == FailureCode.PROTOCOL_MISMATCH, error.code
        assert error.details.server == "0.0" and error.details.client == rpc.PROTOCOL, error.details
    else:
        raise AssertionError("a session of another protocol answered")
    assert scripted.methods() == ["shoal/initialize"], scripted.received()


def test_a_write_in_flight_raises_and_is_not_sent_again():
    scripted = Scripted()
    with scripted.session as session:
        try:
            session.request("test/exit", {}, write=True)
        except rpc.Disconnected as error:
            assert error.method == "test/exit", error.method
            assert "the scripted server exits" in error.stderr, error.stderr
        else:
            raise AssertionError("the write returned")
        session.request("test/echo", {})
    methods = scripted.methods()
    assert methods == ["shoal/initialize", "test/exit", "shoal/initialize", "test/echo"], methods


def test_a_read_in_flight_is_sent_again_on_a_new_process():
    scripted = Scripted()
    with scripted.session as session:
        answered_by = session.request("test/exit_once", {})
    received = scripted.received()
    assert [method for _, method in received] == [
        "shoal/initialize", "test/exit_once", "shoal/initialize", "test/exit_once"], received
    assert received[0][0] != str(answered_by) == received[3][0], received


def test_a_read_that_ends_every_process_raises_after_three():
    scripted = Scripted()
    with scripted.session as session:
        try:
            session.request("test/exit", {})
        except rpc.Disconnected as error:
            assert error.method == "test/exit", error.method
        else:
            raise AssertionError("the read returned")
    assert scripted.methods().count("test/exit") == 3, scripted.received()


def test_a_cancelled_call_raises_once_shoal_confirms():
    scripted = Scripted()
    with scripted.session as session:
        call = session.start(lambda: _runtime.current()("test/wait", {}))
        scripted.wait_for("test/wait")
        assert not call.done()
        call.cancel()
        try:
            call.result(30)
        except rpc.ResponseError as error:
            assert error.code == rpc.REQUEST_CANCELLED, error.code
        else:
            raise AssertionError("the cancelled call returned")
        session.request("test/echo", {})


def test_a_call_that_ends_despite_its_cancellation_returns_its_outcome():
    scripted = Scripted()
    with scripted.session as session:
        call = session.start(lambda: _runtime.current()("test/wait_then_answer", {}))
        scripted.wait_for("test/wait_then_answer")
        call.cancel()
        assert call.result(30) == "answered"


def test_updates_iterate_until_closed():
    scripted = Scripted()
    with scripted.session as session:
        updates = session.follow([Topic.SPACES])
        snapshot = next(updates)
        assert isinstance(snapshot, types.UpdateSnapshot) and not snapshot.resynced, snapshot
        removed = next(updates)
        assert isinstance(removed, types.UpdateRemoved) and removed.key.id == "s1", removed
        updates.close()
        assert list(updates) == []
        assert updates.subscription.startswith("local-"), updates.subscription
    assert scripted.methods()[-1] == "shoal/subscriptions/unsubscribe", scripted.received()


def test_a_subscription_resumes_with_a_resynced_snapshot_after_a_reconnect():
    scripted = Scripted()
    with scripted.session as session:
        with session.follow([Topic.SPACES]) as updates:
            next(updates), next(updates)
            try:
                session.request("test/exit", {}, write=True)
            except rpc.Disconnected:
                pass
            snapshot = next(updates)
            assert isinstance(snapshot, types.UpdateSnapshot) and snapshot.resynced, snapshot
            assert next(updates).key.id == "s1"
    methods = scripted.methods()
    assert methods.count("shoal/subscriptions/subscribe") == 2, methods


def test_a_subscription_that_ends_every_process_raises_after_three():
    scripted = Scripted(SCRIPTED_SUBSCRIBE_ONCE="1")
    with scripted.session as session:
        updates = session.follow([Topic.SPACES])
        next(updates), next(updates)
        try:
            session.request("test/exit", {}, write=True)
        except rpc.Disconnected:
            pass
        try:
            next(updates)
        except rpc.Disconnected as error:
            assert error.method == "shoal/subscriptions/update", error.method
        else:
            raise AssertionError("the subscription went on")
    assert scripted.methods().count("shoal/subscriptions/subscribe") == 4, scripted.received()


def test_an_ended_subscription_raises_its_failure():
    scripted = Scripted()
    with scripted.session as session:
        updates = session.follow([Topic.SPACES])
        next(updates), next(updates)
        session.request("test/end", {"subscription": "1"})
        try:
            next(updates)
        except rpc.RpcError as error:
            assert error.code == FailureCode.NOT_FOUND and error.message == "the space went", error
        else:
            raise AssertionError("the ended subscription went on")
        updates.close()
    assert "shoal/subscriptions/unsubscribe" not in scripted.methods(), scripted.received()


def test_closing_the_session_ends_its_updates_and_raises_pending_calls():
    scripted = Scripted()
    session = scripted.session
    updates = session.follow([Topic.SPACES])
    call = session.start(lambda: _runtime.current()("test/wait", {}))
    scripted.wait_for("test/wait")
    session.close()
    assert [type(update) for update in updates] == [types.UpdateSnapshot, types.UpdateRemoved]
    try:
        call.result(30)
    except rpc.Disconnected:
        pass
    else:
        raise AssertionError("the call outlived its session")


def test_the_default_session_follows_the_working_directory_and_scope():
    scripted = Scripted()
    bin = os.path.join(scripted.directory, "bin")
    os.mkdir(bin)
    shoal = os.path.join(bin, "shoal")
    with open(shoal, "w") as file:
        file.write(f"#!/bin/sh\nexec {sys.executable} {SERVER}\n")
    os.chmod(shoal, stat.S_IRWXU)
    os.environ.update(PATH=bin + os.pathsep + os.environ["PATH"], SCRIPTED_LOG=scripted.log)
    elsewhere = os.path.realpath(tempfile.mkdtemp())
    os.environ.pop("SHOAL_SCOPE_TOKEN", None)
    first = _runtime.current()("test/echo", {})
    assert _runtime.current()("test/echo", {})["pid"] == first["pid"]
    os.chdir(elsewhere)
    moved = _runtime.current()("test/echo", {})
    assert moved["cwd"] == elsewhere and moved["pid"] != first["pid"], moved
    os.environ["SHOAL_SCOPE_TOKEN"] = "token"
    scoped = _runtime.current()("test/echo", {})
    assert scoped["scope"] == "token" and scoped["pid"] != moved["pid"], scoped
    _session._close_defaults()


if __name__ == "__main__":
    signal.alarm(120)
    failures = 0
    for name, test in sorted(globals().items()):
        if name.startswith("test_"):
            try:
                test()
                print(f"ok {name}")
            except Exception:
                failures += 1
                print(f"FAILED {name}")
                traceback.print_exc()
    sys.exit(1 if failures else 0)
