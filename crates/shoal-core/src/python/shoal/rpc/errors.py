# Generated from crates/shoal-rpc/openrpc.json by `shoal run generate`.
"""How a request fails."""
from __future__ import annotations

from typing import Any, Optional

from . import _codec
from ._runtime import ResponseError
from .types import Failure, FailureCode

FAILURE = 1
"""The JSON-RPC error code of every Shoal failure."""


class RpcError(Exception):
    """A failed request: `rpc_code` is its JSON-RPC error code, and a
    Shoal failure's `failure` gives its `code` and details."""

    def __init__(self, rpc_code: int, message: str, failure: Optional[Failure]) -> None:
        super().__init__(message)
        self.rpc_code = rpc_code
        self.message = message
        self.failure = failure

    @property
    def code(self) -> Optional[FailureCode]:
        return self.failure.code if self.failure is not None else None

    @property
    def details(self) -> Any:
        return self.failure.details if self.failure is not None else None

    @classmethod
    def of(cls, error: ResponseError) -> "RpcError":
        failure = None
        if error.code == FAILURE and error.data is not None:
            failure = _codec.decode(Failure, error.data)
        return cls(error.code, error.message, failure)
