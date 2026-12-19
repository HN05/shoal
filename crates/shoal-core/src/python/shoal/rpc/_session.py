# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
"""The runtime that sends shoal.rpc's requests through a `shoal rpc` process:
started on the first call, initialized on every connection, started again
after it ends, and closed when the program exits."""
from __future__ import annotations

import atexit
import itertools
import json
import os
import queue
import subprocess
import tempfile
import threading
import traceback
from typing import Any, Callable, Dict, List, Optional, Sequence, Tuple

from . import _runtime
from ._runtime import ResponseError

COMMAND = ("shoal", "rpc")
CLIENT = "shoal.rpc (Python)"
REQUEST_CANCELLED = -32800
"""The JSON-RPC error code of a request that Shoal confirms it cancelled."""

_INITIALIZE = "shoal/initialize"
_CANCEL = "$/cancelRequest"
_SUBSCRIBE = "shoal/subscriptions/subscribe"
_UNSUBSCRIBE = "shoal/subscriptions/unsubscribe"
_UPDATE = "shoal/subscriptions/update"
_STDERR_TAIL = 4000
_EXIT_WAIT = 10.0
_FRUITLESS_CONNECTIONS = 3
"""How many processes in a row may end without answering a request before
the session stops starting another for what was in flight."""


class Disconnected(Exception):
    """The `shoal rpc` process ended before it answered `method`. A write may
    have taken effect: read what it changes before sending it again.
    `stderr` is the end of what the process printed."""

    def __init__(self, method: str, stderr: str) -> None:
        detail = f": {stderr.strip()}" if stderr.strip() else ""
        super().__init__(f"`shoal rpc` ended before it answered {method}{detail}")
        self.method = method
        self.stderr = stderr


class _Pending:
    """A request that waits for its reply, under its ID on one connection."""

    def __init__(self, method: str, params: Dict[str, Any], write: bool,
                 notification: Optional[Tuple[str, Callable[[Any], None]]] = None,
                 stream: Optional["_Stream"] = None, unsubscribe: bool = False) -> None:
        self.method = method
        self.params = params
        self.write = write
        self.notification = notification
        self.stream = stream
        self.unsubscribe = unsubscribe
        self.id: Optional[int] = None
        self.connection: Optional[_Connection] = None
        self.sent = False
        self.cancel_requested = False
        self._done = threading.Event()
        self._result: Any = None
        self._error: Optional[BaseException] = None

    def finish(self, result: Any = None, error: Optional[BaseException] = None) -> None:
        if self._done.is_set():
            return
        self._result, self._error = result, error
        self._done.set()

    def wait(self) -> Any:
        self._done.wait()
        if self._error is not None:
            raise self._error
        return self._result


class _Stream:
    """A subscription that outlives its connection: the session subscribes
    again after a reconnect and reports it under the ID it first gave."""

    def __init__(self, local: str, params: Dict[str, Any],
                 handler: Callable[[Any], None]) -> None:
        self.local = local
        self.params = params
        self.handler = handler
        self.server: Optional[str] = None
        self.connection: Optional[_Connection] = None
        self.resynced = False
        self.failed: Optional[Callable[[Optional[BaseException]], None]] = None
        self.failure: Optional[Tuple[Optional[BaseException]]] = None


class _Connection:
    """One `shoal rpc` process and the subscriptions it serves, by their
    IDs there."""

    def __init__(self, session: "Session") -> None:
        self._stderr = tempfile.TemporaryFile()
        self.process = subprocess.Popen(
            session.command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=self._stderr, cwd=session.cwd, env=session.env)
        self.alive = True
        self.answered = False
        self.streams: Dict[str, _Stream] = {}
        self._writing = threading.Lock()
        self._closing = threading.Lock()

    def send(self, message: Dict[str, Any]) -> None:
        body = json.dumps(dict(message, jsonrpc="2.0")).encode()
        stdin = self.process.stdin
        assert stdin is not None
        with self._writing:
            stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
            stdin.flush()

    def read(self) -> Optional[Dict[str, Any]]:
        """The next message, or None once the process ended its output."""
        stdout = self.process.stdout
        assert stdout is not None
        length = None
        while True:
            line = stdout.readline()
            if not line:
                return None
            line = line.strip()
            if not line:
                break
            name, _, value = line.partition(b":")
            if name.strip().lower() == b"content-length":
                length = int(value)
        if length is None:
            return None
        body = stdout.read(length)
        if len(body) < length:
            return None
        message = json.loads(body)
        return message if isinstance(message, dict) else {}

    def stderr_tail(self) -> str:
        try:
            self._stderr.seek(0, os.SEEK_END)
            size = self._stderr.tell()
            self._stderr.seek(max(0, size - _STDERR_TAIL))
            return self._stderr.read().decode("utf-8", "replace")
        except (OSError, ValueError):
            return ""

    def close(self) -> None:
        """End the process's input, which ends the session, and reap it."""
        with self._closing:
            try:
                if self.process.stdin is not None:
                    self.process.stdin.close()
            except OSError:
                pass
            try:
                self.process.wait(_EXIT_WAIT)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()


_calling = threading.local()


class Session:
    """One caller's connection to Shoal through `command`, by default
    `shoal rpc`, run in `cwd` with `env`. It starts the process on the
    first request and again after the process ends. A write in flight then
    raises `Disconnected`; a read is sent again, and each subscription
    resumes with a snapshot marked `resynced`."""

    def __init__(self, command: Sequence[str] = COMMAND, *, cwd: Optional[str] = None,
                 env: Optional[Dict[str, str]] = None, client: str = CLIENT) -> None:
        self.command = list(command)
        self.cwd = cwd
        self.env = env
        self.client = client
        self.initialized: Any = None
        """What `shoal/initialize` answered on the current connection."""
        self._lock = threading.RLock()
        self._connecting = threading.Lock()
        self._connection: Optional[_Connection] = None
        self._ids = itertools.count(1)
        self._local_ids = itertools.count(1)
        self._pending: Dict[int, _Pending] = {}
        self._streams: Dict[str, _Stream] = {}
        self._closed = False
        self._fruitless = 0
        self._notifications: "queue.Queue[Tuple[Callable[[Any], None], Any]]" = queue.Queue()
        self._dispatcher: Optional[threading.Thread] = None

    def __enter__(self) -> "Session":
        return self

    def __exit__(self, *_: Any) -> None:
        self.close()

    def request(self, method: str, params: Dict[str, Any],
                notification: Optional[Tuple[str, Callable[[Any], None]]] = None,
                *, write: bool = False) -> Any:
        """Send `method` and wait for its result: the request function that
        `shoal.rpc.install` takes."""
        if method == _UNSUBSCRIBE:
            return self._unsubscribe(params)
        pending = _Pending(method, params, write, notification)
        call = getattr(_calling, "call", None)
        if call is not None:
            call._attach(self, pending)
        self._send(pending)
        return pending.wait()

    def start(self, function: Callable[..., Any], *args: Any, **kwargs: Any) -> "Call":
        """Call the generated `function` through this session without
        waiting for its reply."""
        return Call(self.request, function, args, kwargs)

    def follow(self, topics: List[Any]) -> "Updates":
        """Subscribe to `topics` through this session."""
        return Updates(self.request, topics)

    def close(self) -> None:
        """End the process. Pending requests raise `Disconnected`, and
        iterators of its updates end."""
        with self._lock:
            self._closed = True
            connection, self._connection = self._connection, None
        if connection is not None:
            connection.close()

    def _connect(self) -> _Connection:
        """The live connection, started and initialized when there is none."""
        with self._connecting:
            with self._lock:
                if self._closed:
                    raise RuntimeError("this shoal.rpc session is closed")
                if self._connection is not None and self._connection.alive:
                    return self._connection
            connection = _Connection(self)
            threading.Thread(target=self._read, args=(connection,), daemon=True,
                             name="shoal.rpc reader").start()
            from . import PROTOCOL
            params = {"client": self.client, "protocol": PROTOCOL}
            pending = _Pending(_INITIALIZE, params, write=False)
            if self._send_on(connection, pending):
                connection.close()
                raise Disconnected(_INITIALIZE, connection.stderr_tail())
            try:
                result = pending.wait()
            except ResponseError as error:
                connection.close()
                from .errors import RpcError
                raise RpcError.of(error) from None
            except BaseException:
                connection.close()
                raise
            from . import _codec, types
            with self._lock:
                closed = self._closed
                if not closed:
                    self._connection = connection
                    self.initialized = _codec.decode(types.Initialized, result)
            if closed:
                connection.close()
                raise RuntimeError("this shoal.rpc session is closed")
            return connection

    def _send(self, pending: _Pending) -> None:
        """Send `pending` on the live connection, again on a new one when the
        process ended before taking it whole."""
        while self._send_on(self._connect(), pending):
            pass

    def _send_on(self, connection: _Connection, pending: _Pending) -> bool:
        """Send `pending` on `connection`; whether the process ended before it
        took the request whole, which leaves sending it again to the caller."""
        with self._lock:
            if pending.cancel_requested:
                pending.finish(error=ResponseError(
                    REQUEST_CANCELLED, "the request was cancelled before it was sent"))
                return False
            if not connection.alive:
                return True
            pending.id = next(self._ids)
            pending.connection = connection
            pending.sent = False
            self._pending[pending.id] = pending
        message = {"id": pending.id, "method": pending.method, "params": pending.params}
        try:
            connection.send(message)
        except (OSError, ValueError):
            with self._lock:
                owned = self._pending.pop(pending.id, None) is pending
            self._lost(connection)
            return owned
        with self._lock:
            pending.sent = True
            late_cancel = pending.cancel_requested
        if late_cancel:
            self._send_cancel(connection, pending.id)
        return False

    def _cancel(self, pending: _Pending) -> None:
        with self._lock:
            pending.cancel_requested = True
            sent = pending.sent and self._pending.get(pending.id or 0) is pending
            connection, id = pending.connection, pending.id
        if sent and connection is not None and id is not None:
            self._send_cancel(connection, id)

    @staticmethod
    def _send_cancel(connection: _Connection, id: int) -> None:
        try:
            connection.send({"method": _CANCEL, "params": {"id": id}})
        except (OSError, ValueError):
            pass

    def _read(self, connection: _Connection) -> None:
        while True:
            try:
                message = connection.read()
            except (OSError, ValueError):
                message = None
            if message is None:
                self._lost(connection)
                return
            if "method" not in message and "id" in message:
                self._respond(connection, message)
            elif message.get("method") == _UPDATE:
                self._notify(connection, message.get("params"))

    def _respond(self, connection: _Connection, message: Dict[str, Any]) -> None:
        with self._lock:
            pending = self._pending.pop(message["id"], None) \
                if isinstance(message["id"], int) else None
        if pending is None:
            return
        if pending.method != _INITIALIZE:
            connection.answered = True
        if "error" in message:
            error = message["error"] if isinstance(message["error"], dict) else {}
            failure = ResponseError(error.get("code", 0), error.get("message", ""),
                                    error.get("data"))
            if pending.stream is not None:
                from .errors import RpcError
                self._fail_stream(pending.stream, RpcError.of(failure))
            else:
                pending.finish(error=failure)
            return
        result = message.get("result")
        server = result.get("subscription") if isinstance(result, dict) else None
        if pending.stream is not None:
            self._resubscribed(connection, pending.stream, server)
        elif pending.notification is not None and isinstance(server, str):
            stream = _Stream(f"local-{next(self._local_ids)}", pending.params,
                             pending.notification[1])
            with self._lock:
                self._streams[stream.local] = stream
                stream.server, stream.connection = server, connection
                connection.streams[server] = stream
            result = dict(result, subscription=stream.local)
        pending.finish(result=result)

    def _resubscribed(self, connection: _Connection, stream: _Stream,
                      server: Optional[str]) -> None:
        with self._lock:
            kept = self._streams.get(stream.local) is stream
            if kept and isinstance(server, str):
                stream.server, stream.connection = server, connection
                connection.streams[server] = stream
        if not kept and isinstance(server, str):
            pending = _Pending(_UNSUBSCRIBE, {"subscription": server}, write=False,
                               unsubscribe=True)
            self._send_on(connection, pending)

    def _notify(self, connection: _Connection, params: Any) -> None:
        if not isinstance(params, dict):
            return
        update = params.get("update")
        kind = update.get("kind") if isinstance(update, dict) else None
        with self._lock:
            stream = connection.streams.get(params.get("subscription"))
            if stream is None:
                return
            if stream.resynced and kind == "snapshot":
                update = dict(update, resynced=True)
                stream.resynced = False
            if kind == "ended":
                connection.streams.pop(stream.server or "", None)
                self._streams.pop(stream.local, None)
        self._dispatch(stream.handler, dict(params, subscription=stream.local, update=update))

    def _unsubscribe(self, params: Dict[str, Any]) -> Any:
        with self._lock:
            stream = self._streams.pop(params.get("subscription"), None)
            connection = stream.connection if stream is not None else None
            if stream is not None and connection is not None:
                connection.streams.pop(stream.server or "", None)
        if stream is None:
            pending = _Pending(_UNSUBSCRIBE, params, write=False)
            self._send(pending)
            return pending.wait()
        if connection is None or not connection.alive:
            return None
        pending = _Pending(_UNSUBSCRIBE, {"subscription": stream.server}, write=False,
                           unsubscribe=True)
        self._send_on(connection, pending)
        return pending.wait()

    def _lost(self, connection: _Connection) -> None:
        """Settle what `connection` carried once its process ended: fail its
        writes, and send its reads and subscriptions on a new one."""
        with self._lock:
            if not connection.alive:
                return
            connection.alive = False
            current = self._connection is connection
            if current:
                self._connection = None
            lost = [pending for pending in self._pending.values()
                    if pending.connection is connection]
            for pending in lost:
                self._pending.pop(pending.id or 0, None)
            streams = list(connection.streams.values())
            connection.streams.clear()
            closed = self._closed
            if current:
                self._fruitless = 0 if connection.answered else self._fruitless + 1
            retry = current and not closed and self._fruitless < _FRUITLESS_CONNECTIONS
        connection.close()
        stderr = connection.stderr_tail()
        replay = []
        for pending in lost:
            if pending.unsubscribe:
                pending.finish(result=None)
            elif pending.stream is not None:
                streams.append(pending.stream)
            elif retry and not pending.write and not pending.cancel_requested:
                replay.append(pending)
            else:
                pending.finish(error=Disconnected(pending.method, stderr))
        if not retry or not (replay or streams):
            for stream in streams:
                self._fail_stream(stream, None if closed else Disconnected(_UPDATE, stderr))
            return
        self._resume(replay, streams)

    def _resume(self, replay: List[_Pending], streams: List[_Stream]) -> None:
        """Send the reads `replay` and subscribe `streams` again on a new
        connection. Once one fails to go, it and the rest end with what
        failed."""
        work: List[Tuple[Optional[_Pending], Optional[_Stream]]] = \
            [(pending, None) for pending in replay] + [(None, stream) for stream in streams]
        for index, (pending, stream) in enumerate(work):
            try:
                if pending is not None:
                    self._send(pending)
                elif stream is not None:
                    stream.resynced = True
                    self._send(_Pending(_SUBSCRIBE, stream.params, write=False, stream=stream))
            except BaseException as error:
                for pending, stream in work[index:]:
                    if pending is not None:
                        pending.finish(error=error)
                    elif stream is not None:
                        self._fail_stream(stream, error)
                return

    def _fail_stream(self, stream: _Stream, error: Optional[BaseException]) -> None:
        """End `stream` with `error`, or without one once the session closed.
        A stream that nobody watches for its end yet keeps it until then."""
        with self._lock:
            stream.failure = (error,)
            failed = stream.failed
            if failed is not None:
                self._streams.pop(stream.local, None)
        if failed is not None:
            self._dispatch(failed, error)

    def _on_failure(self, local: str, failed: Callable[[Optional[BaseException]], None]) -> None:
        """Call `failed` once the subscription `local` ends other than by its
        own update, as after a reconnect fails."""
        with self._lock:
            stream = self._streams.get(local)
            if stream is not None and stream.failure is None:
                stream.failed = failed
                return
            self._streams.pop(local, None)
        failed(stream.failure[0] if stream is not None and stream.failure else None)

    def _dispatch(self, handler: Callable[[Any], None], value: Any) -> None:
        """Call `handler` with `value` on the session's one dispatch thread,
        in order, so a handler may send requests of its own."""
        with self._lock:
            if self._dispatcher is None:
                self._dispatcher = threading.Thread(target=self._run_handlers, daemon=True,
                                                    name="shoal.rpc notifications")
                self._dispatcher.start()
        self._notifications.put((handler, value))

    def _run_handlers(self) -> None:
        while True:
            handler, value = self._notifications.get()
            try:
                handler(value)
            except Exception:
                traceback.print_exc()


class Call:
    """A request sent without waiting for its reply. `cancel` asks Shoal to
    drop it; `result` then gives the reply Shoal sends, which is the outcome
    when the request ended first, or an `RpcError` with `rpc_code`
    `REQUEST_CANCELLED` once Shoal confirms the cancellation."""

    def __init__(self, request: _runtime.Request, function: Callable[..., Any],
                 args: Tuple[Any, ...], kwargs: Dict[str, Any]) -> None:
        self._request = request
        self._lock = threading.Lock()
        self._target: Optional[Tuple[Session, _Pending]] = None
        self._cancelled = False
        self._done = threading.Event()
        self._result: Any = None
        self._error: Optional[BaseException] = None
        threading.Thread(target=self._run, args=(function, args, kwargs), daemon=True,
                         name="shoal.rpc call").start()

    def _run(self, function: Callable[..., Any], args: Tuple[Any, ...],
             kwargs: Dict[str, Any]) -> None:
        _runtime.bind(self._request)
        _calling.call = self
        try:
            self._result = function(*args, **kwargs)
        except BaseException as error:
            self._error = error
        finally:
            _calling.call = None
            _runtime.bind(None)
            self._done.set()

    def _attach(self, session: Session, pending: _Pending) -> None:
        with self._lock:
            self._target = (session, pending)
            if self._cancelled:
                pending.cancel_requested = True

    def cancel(self) -> None:
        """Ask Shoal to cancel the request. A read stops; a write that Shoal
        already started runs to its end."""
        with self._lock:
            self._cancelled = True
            target = self._target
        if target is not None:
            session, pending = target
            session._cancel(pending)

    def done(self) -> bool:
        return self._done.is_set()

    def result(self, timeout: Optional[float] = None) -> Any:
        """The call's result, or what it raised, waiting up to `timeout`
        seconds; `TimeoutError` once that passes."""
        if not self._done.wait(timeout):
            raise TimeoutError("the call has no reply yet")
        if self._error is not None:
            raise self._error
        return self._result


_CLOSED = object()


class Updates:
    """The updates of a subscription, in order, until `close` ends it or it
    ends on its own: an `ended` update raises `RpcError` with its failure,
    and a reconnect that fails raises what failed."""

    def __init__(self, request: _runtime.Request, topics: List[Any]) -> None:
        from . import subscriptions
        self._request = request
        self._queue: "queue.Queue[Any]" = queue.Queue()
        self._open = True
        self.subscription: str = _through(request, subscriptions.subscribe, topics=topics,
                                          on_update=self._queue.put).subscription
        session = getattr(request, "__self__", None)
        if isinstance(session, Session):
            session._on_failure(self.subscription, self._failed)

    def _failed(self, error: Optional[BaseException]) -> None:
        self._queue.put(_CLOSED if error is None else error)

    def __iter__(self) -> "Updates":
        return self

    def __next__(self) -> Any:
        if not self._open and self._queue.empty():
            raise StopIteration
        item = self._queue.get()
        if item is _CLOSED:
            self._open = False
            raise StopIteration
        if isinstance(item, BaseException):
            self._open = False
            raise item
        update = item.update
        if getattr(update, "kind", None) == "ended":
            self._open = False
            from .errors import FAILURE, RpcError
            raise RpcError(FAILURE, update.message, update.failure)
        return update

    def close(self) -> None:
        """Unsubscribe, and end the iteration."""
        if not self._open:
            return
        self._open = False
        from . import subscriptions
        from .errors import RpcError
        try:
            _through(self._request, subscriptions.unsubscribe, self.subscription)
        except (Disconnected, RpcError):
            pass
        self._queue.put(_CLOSED)

    def __enter__(self) -> "Updates":
        return self

    def __exit__(self, *_: Any) -> None:
        self.close()


def _through(request: _runtime.Request, function: Callable[..., Any], *args: Any,
             **kwargs: Any) -> Any:
    """Call `function` with its request sent through `request`."""
    before = getattr(_runtime._bound, "request", None)
    _runtime.bind(request)
    try:
        return function(*args, **kwargs)
    finally:
        _runtime.bind(before)


def start(function: Callable[..., Any], *args: Any, **kwargs: Any) -> Call:
    """Call the generated `function` without waiting for its reply, through
    the request function that the next call would use."""
    return Call(_runtime.current(), function, args, kwargs)


def follow(topics: List[Any]) -> Updates:
    """Subscribe to `topics` through the request function that the next
    call would use, and iterate over the updates."""
    return Updates(_runtime.current(), topics)


_defaults: Dict[Tuple[str, Tuple[Tuple[str, str], ...]], Session] = {}
_defaults_lock = threading.Lock()


def default() -> Session:
    """The session of this process's caller: its working directory and
    Shoal's variables, such as its scope token. A change of either starts
    another session, since the space a call acts on may change with it."""
    cwd = os.getcwd()
    variables = tuple(sorted((name, value) for name, value in os.environ.items()
                             if name.startswith("SHOAL_")))
    key = (cwd, variables)
    with _defaults_lock:
        session = _defaults.get(key)
        if session is None or session._closed:
            session = _defaults[key] = Session(cwd=cwd)
        return session


@atexit.register
def _close_defaults() -> None:
    with _defaults_lock:
        sessions = list(_defaults.values())
        _defaults.clear()
    for session in sessions:
        session.close()
