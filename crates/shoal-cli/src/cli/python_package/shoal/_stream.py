"""Own a follow command for the lifetime of its iterator."""
from __future__ import annotations

import subprocess
import tempfile
from contextlib import ExitStack, contextmanager
from typing import BinaryIO, Generator, Iterator, List, Optional, Tuple, TypeVar, Union

T = TypeVar("T")


class Stream(Iterator[T]):
    def __init__(self, entries: Generator[T, None, None]) -> None:
        self._entries = entries

    def __iter__(self) -> Iterator[T]:
        # A loop can release its generator on break even if the caller keeps the stream.
        yield from self._entries

    def __next__(self) -> T:
        return next(self._entries)

    def close(self) -> None:
        self._entries.close()


@contextmanager
def running(argv: List[str], stdin: Optional[Union[str, bytes]]) -> Iterator[
    Tuple[subprocess.Popen[bytes], BinaryIO]
]:
    # Neither stdin nor stderr may block the child while the caller reads stdout.
    with ExitStack() as files:
        source: Union[int, BinaryIO] = subprocess.DEVNULL
        if stdin is not None:
            source = files.enter_context(tempfile.TemporaryFile())
            source.write(stdin.encode("utf-8") if isinstance(stdin, str) else stdin)
            source.seek(0)
        errors = files.enter_context(tempfile.TemporaryFile())
        with subprocess.Popen(argv, stdin=source, stdout=subprocess.PIPE, stderr=errors) as child:
            try:
                yield child, errors
            finally:
                if child.poll() is None:
                    child.kill()


def finish(child: subprocess.Popen[bytes], errors: BinaryIO) -> Tuple[int, str]:
    status = child.wait()
    errors.seek(0)
    return status, errors.read().decode("utf-8", "replace")
