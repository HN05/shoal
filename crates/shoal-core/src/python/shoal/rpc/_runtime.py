# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
"""What the generated functions call: the request function a runtime
installs, which sends one request and returns its result."""
from __future__ import annotations

from typing import Any, Callable, Dict, List, Optional, Tuple

from . import _codec

Notification = Tuple[str, Callable[[Any], None]]
"""A notification's method, and what to call with the params of each."""

Request = Callable[..., Any]
"""Send the request `method` with `params`, a dict, and return its result,
or raise `ResponseError`. A third argument, a `Notification`, asks to hear
the notifications the request starts. The keyword `write` is true for a
method that writes, which a runtime never sends twice."""


class ResponseError(Exception):
    """A JSON-RPC error response, as a runtime raises it."""

    def __init__(self, code: int, message: str, data: Any = None) -> None:
        super().__init__(message)
        self.code = code
        self.message = message
        self.data = data


_installed: List[Request] = []


def install(request: Request) -> None:
    """Send every later call's request through `request`."""
    _installed[:] = [request]


def call(method: str, params: List[Tuple[str, Any, Any]], result: Any,
         notification: Optional[Tuple[str, Any, Callable[[Any], None]]] = None,
         write: bool = False) -> Any:
    """Send `method` with `params`, each a JSON name, a type and a value that
    None leaves out, and decode its result as `result`."""
    if not _installed:
        raise RuntimeError("no runtime sends shoal.rpc's requests: call shoal.rpc.install first")
    encoded: Dict[str, Any] = {name: _codec.encode(kind, value)
                               for name, kind, value in params if value is not None}
    arguments: List[Any] = [method, encoded]
    if notification is not None:
        name, kind, handler = notification
        arguments.append((name, lambda value: handler(_codec.decode(kind, value))))
    try:
        value = _installed[0](*arguments, write=write)
    except ResponseError as error:
        from .errors import RpcError
        raise RpcError.of(error) from None
    return _codec.decode(result, value)
