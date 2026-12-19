"""Calls of the Python bindings against an isolated `shoal rpc` session.
Arguments: the directory to import `shoal` from, the session's socket and
the selector of a workspace."""
import os
import sys
import traceback

sys.path[:0] = [sys.argv[1], os.path.dirname(os.path.abspath(__file__))]

from shoal import rpc  # noqa: E402
from shoal.rpc import agents, spaces, subscriptions, threads, types  # noqa: E402
from shoal.rpc.types import FailureCode, ThreadKind, ThreadState, Topic  # noqa: E402
from transport import Session  # noqa: E402

SOCKET, SPACE = sys.argv[2], sys.argv[3]
ABOVE_DOUBLES = 2**53 + 1


def connect():
    session = Session(SOCKET)
    rpc.install(session.request)
    return session


def test_initialize_with_the_generated_protocol():
    connect()
    initialized = rpc.initialize(protocol=rpc.PROTOCOL, client="tests")
    assert initialized.protocol == rpc.PROTOCOL, initialized


def test_initialize_with_another_protocol_fails():
    session = connect()
    try:
        rpc.initialize(protocol="0.0", client="tests")
    except rpc.RpcError as error:
        assert error.code == FailureCode.PROTOCOL_MISMATCH, error.code
        assert isinstance(error.details, types.DetailsProtocolMismatch), error.details
        assert error.details.client == "0.0", error.details
    else:
        raise AssertionError("initialize accepted another protocol")
    finally:
        session.close()


def test_a_structured_error_carries_its_failure_code():
    try:
        threads.show("s999999/t1")
    except rpc.RpcError as error:
        assert error.code == FailureCode.NOT_FOUND, (error.code, error.message)
        assert error.rpc_code == rpc.errors.FAILURE, error.rpc_code
    else:
        raise AssertionError("the thread exists")


def test_enum_inputs_absent_fields_and_wide_integers():
    opened = threads.open(name="Handle empty input", body="Return early.", kind=ThreadKind.REQUEST,
                          to=SPACE)
    assert opened.kind == ThreadKind.REQUEST, opened.kind
    assert opened.resolution is None, opened.resolution
    assert isinstance(opened.id, int), opened.id
    post = opened.posts[0]
    assert isinstance(post.id, int) and post.text == "Return early.", post
    listed = threads.list(space=SPACE, state=ThreadState.OPEN)
    assert any(thread.id == opened.id for thread in listed.threads), listed


def test_empty_arrays_and_tagged_variants():
    listed = threads.list(space=SPACE, state=ThreadState.RESOLVED)
    assert listed.threads == [], listed
    entity = spaces.resolve(SPACE).entity
    assert isinstance(entity, types.EntitySpace) and entity.kind == types.EntityKind.SPACE, entity
    assert entity.id in [space.id for space in spaces.list()], entity.id


def test_integers_above_doubles_travel_exactly():
    try:
        thread = types.ItemNumber(space_number=int(SPACE[1:]), item=1, number=SPACE + "/t1")
        agents.interrupt(SPACE, expected=types.Expected(thread=thread, turn=ABOVE_DOUBLES))
    except rpc.RpcError as error:
        assert error.code == FailureCode.NOT_FOUND, (error.code, error.message)
    else:
        raise AssertionError("interrupted a turn no agent runs")
    sent = SESSION[0].sent[-1][1]["expected"]["turn"]
    assert sent == str(ABOVE_DOUBLES), sent


def test_a_subscription_delivers_a_snapshot_then_a_change():
    updates = []
    subscribed = subscriptions.subscribe(topics=[Topic.THREADS], on_update=updates.append)
    SESSION[0].pump()
    snapshot = updates[0]
    assert snapshot.subscription == subscribed.subscription, snapshot
    assert isinstance(snapshot.update, types.UpdateSnapshot), snapshot.update
    threads.open(name="A change", body="Notice me.", to=SPACE)
    while len(updates) < 2:
        SESSION[0].pump()
    change = updates[1].update
    assert isinstance(change, types.UpdateChanged), change
    assert isinstance(change.record, types.KeyedThread), change.record
    assert change.record.key.kind == types.RecordKind.THREAD, change.record.key


SESSION = []

if __name__ == "__main__":
    failures = 0
    for name, test in list(globals().items()):
        if not name.startswith("test_"):
            continue
        if not SESSION and not name.startswith("test_initialize"):
            SESSION.append(connect())
            rpc.initialize(protocol=rpc.PROTOCOL, client="tests")
        try:
            test()
            print(f"ok {name}")
        except Exception:
            failures += 1
            print(f"FAILED {name}")
            traceback.print_exc()
    sys.exit(1 if failures else 0)
