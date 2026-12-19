"""The session runtime against an isolated session. Arguments: the
directory to import `shoal` from, the session's socket and the selector of
a workspace."""
import os
import signal
import sys
import traceback

sys.path[:0] = [sys.argv[1]]

from shoal import rpc  # noqa: E402
from shoal.rpc import alerts, approvals, edits, spaces, threads, types  # noqa: E402
from shoal.rpc.types import ThreadKind, Topic  # noqa: E402

SOCKET, SPACE = sys.argv[2], sys.argv[3]
BRIDGE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "bridge.py")


def test_one_session_calls_follows_and_cancels():
    with rpc.Session([sys.executable, BRIDGE, SOCKET]) as session:
        rpc.install(session.request)
        with session.follow([Topic.THREADS]) as updates:
            snapshot = next(updates)
            assert isinstance(snapshot, types.UpdateSnapshot), snapshot
            opened = threads.open(name="Follow me", body="Over one session.", to=SPACE,
                                  kind=ThreadKind.QUESTION)
            change = next(updates)
            assert isinstance(change, types.UpdateChanged), change
            assert change.record.record.id == opened.id, change.record
        listed = threads.list(space=SPACE)
        assert any(thread.id == opened.id for thread in listed.threads), listed
        assert spaces.resolve(SPACE).entity.kind == types.EntityKind.SPACE
        waiting = session.start(threads.await_post, opened.selector,
                                after=opened.posts[-1].id)
        waiting.cancel()
        try:
            waiting.result(30)
        except rpc.RpcError as error:
            assert error.rpc_code == rpc.REQUEST_CANCELLED, (error.rpc_code, error.message)
        else:
            raise AssertionError("the cancelled wait returned")
        assert threads.show(opened.selector).id == opened.id


def test_the_coordination_methods_decode_their_results():
    with rpc.Session([sys.executable, BRIDGE, SOCKET]) as session:
        rpc.install(session.request)
        opened = threads.open(name="Edits for this", body="Track them.", to=SPACE)
        switched = threads.switch(thread=opened.selector, space=SPACE)
        assert switched is not None and switched.id == opened.id, switched
        assert threads.current(space=SPACE).id == opened.id
        assert threads.switch(space=SPACE) is None
        assert threads.current(space=SPACE) is None
        assert edits.list(space=SPACE) == []
        assert isinstance(approvals.list(), list)
        reopened = threads.reopen(threads.resolve(opened.selector,
                                                  outcome=types.Outcome.WITHDRAWN).selector)
        assert reopened.resolution is None, reopened.resolution


def test_an_alert_to_a_space_decodes_and_lists():
    with rpc.Session([sys.executable, BRIDGE, SOCKET]) as session:
        rpc.install(session.request)
        sent = alerts.send(text="Rebased.", to=types.RecipientsSpace(space=SPACE))
        assert isinstance(sent, types.Sent), sent
        listed = alerts.list(of=types.AlertsOfSpace(space=SPACE), keep_unread=True)
        assert any(alert.message == "Rebased." for alert in listed), listed


if __name__ == "__main__":
    signal.alarm(120)
    failures = 0
    for name, test in list(globals().items()):
        if name.startswith("test_"):
            try:
                test()
                print(f"ok {name}")
            except Exception:
                failures += 1
                print(f"FAILED {name}")
                traceback.print_exc()
    sys.exit(1 if failures else 0)
