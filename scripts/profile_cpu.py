#!/usr/bin/env python3
"""Show which functions of a running process of yours use its CPU time.

Samples the stacks of every thread through the kernel's perf events, for a
machine without perf, whose install needs root. It counts user-space time
only, which Linux allows without root by default. It neither stops the
process nor reads its memory. The binary needs its symbols, as a `profiling`
build has, and frame pointers for callers, as Rust keeps on aarch64.

  python3 scripts/profile_cpu.py PID --duration 20
  python3 scripts/profile_cpu.py PID --under shoal_agents

`self` is time in the function itself and `total` adds what it called.
docs/profiling.md says when to use it."""
import argparse
import bisect
import collections
import ctypes
import mmap
import os
import platform
import re
import struct
import subprocess
import sys
import time
from pathlib import Path

SYSCALL = {"aarch64": 241, "x86_64": 298}
ENABLE = 0x2400
SAMPLE_CALLCHAIN = 1 << 5
RECORD_LOST = 2
RECORD_SAMPLE = 9
# Disabled at first, without the kernel, the hypervisor or their stacks.
FLAGS = 1 | 1 << 5 | 1 << 6 | 1 << 21
CONTEXT_MARKS = 2 ** 64 - 4096
# Three times what a busy thread writes between two drains at the default rate.
RING = 64 * 1024
HEAD, TAIL = 1024, 1032


def attributes(rate):
    """A perf_event_attr of the thread's CPU clock, sampled `rate` times a
    second: type software, 112 bytes, config task clock, by frequency."""
    return struct.pack("<IIQQQQQ", 1, 112, 1, rate, SAMPLE_CALLCHAIN, 0,
                       FLAGS | 1 << 10).ljust(112, b"\0")


def records(data):
    """The call chains, innermost address first, of a buffer's records, and
    how many samples the kernel had no room for."""
    chains, lost, at = [], 0, 0
    while at + 8 <= len(data):
        kind, _, size = struct.unpack_from("<IHH", data, at)
        if size < 8 or at + size > len(data):
            break
        if kind == RECORD_LOST:
            lost += struct.unpack_from("<Q", data, at + 16)[0]
        if kind == RECORD_SAMPLE:
            count, = struct.unpack_from("<Q", data, at + 8)
            chain = struct.unpack_from(f"<{count}Q", data, at + 16)
            chains.append([address for address in chain if address < CONTEXT_MARKS])
        at += size
    return chains, lost


class Thread:
    """The samples of one thread, read from the ring the kernel fills."""

    def __init__(self, tid, rate):
        libc = ctypes.CDLL(None, use_errno=True)
        attr = ctypes.create_string_buffer(attributes(rate), 112)
        self.fd = libc.syscall(SYSCALL[platform.machine()], attr, tid, -1, -1, 8)
        if self.fd < 0:
            raise OSError(ctypes.get_errno(), "perf_event_open")
        try:
            self.ring = mmap.mmap(self.fd, mmap.PAGESIZE + RING)
        except OSError:
            os.close(self.fd)
            raise
        libc.ioctl(self.fd, ENABLE, 0)

    def drain(self):
        head, tail = struct.unpack_from("<QQ", self.ring, HEAD)
        start, end = tail % RING, head % RING
        data = self.ring[mmap.PAGESIZE:]
        found = data[start:end] if start <= end else data[start:] + data[:end]
        struct.pack_into("<Q", self.ring, TAIL, head)
        return records(found if head != tail else b"")

    def close(self):
        self.ring.close()
        os.close(self.fd)


class Images:
    """Where `pid` has its binary and libraries in memory."""

    def __init__(self, pid):
        self.binary = os.readlink(f"/proc/{pid}/exe")
        self.maps = [(int(low, 16), int(high, 16), int(offset, 16), path)
                     for low, high, offset, path in re.findall(
                         r"^(\w+)-(\w+) \S+ (\w+) \S+ \S+ *(.*)$",
                         Path(f"/proc/{pid}/maps").read_text(), re.M)]
        self.base = min(low - offset for low, _, offset, path in self.maps
                        if path == self.binary)


class Symbols:
    """The functions of the binary of `images`."""

    def __init__(self, images):
        self.images = images
        binary = images.binary
        table = subprocess.run(["nm", "--defined-only", binary], check=True,
                               capture_output=True, text=True).stdout
        rows = sorted((int(address, 16), name) for address, kind, name in
                      (line.split(" ", 2) for line in table.splitlines()) if kind in "tTwW")
        self.addresses = [address for address, _ in rows]
        self.names = [name for _, name in rows]
        if len(rows) < 1000:
            sys.exit(f"{binary} has no symbols; run a `profiling` build")

    def name(self, address):
        for low, high, _, path in self.images.maps:
            if low <= address < high and path != self.images.binary:
                return f"[{os.path.basename(path) or 'anonymous'}]"
        at = bisect.bisect_right(self.addresses, address - self.images.base) - 1
        return self.names[at] if at >= 0 else "[unknown]"


def plain(name):
    """A symbol without its hash and closure numbers."""
    return re.sub(r"::h[0-9a-f]{16}$|\[[0-9a-f]{8,16}\]|(::\{\{closure\}\}|::\{closure#\d+\})+", "", name)


def demangled(names):
    """Each of `names` as the source writes it."""
    names = list(names)
    written = subprocess.run(["c++filt"], input="\n".join(names), check=True,
                             capture_output=True, text=True).stdout.splitlines()
    return dict(zip(names, map(plain, written)))


def costs(stacks):
    """How many of `stacks` each function was in itself, and in or below."""
    own, total = collections.Counter(), collections.Counter()
    for stack in stacks:
        own[stack[0]] += 1
        total.update(set(stack))
    return own, total


def running_threads(pid):
    """The threads of `pid`, none once it has ended."""
    try:
        return os.listdir(f"/proc/{pid}/task")
    except (FileNotFoundError, ProcessLookupError):
        return []


def sampled(pid, rate, duration):
    """Every chain sampled over `duration` seconds or until `pid` ends,
    threads that start meanwhile included, with how many samples were lost,
    the error of each thread the kernel refused to sample and the seconds
    sampled."""
    threads, refused, chains, lost = {}, {}, [], 0
    began, more = time.monotonic(), True
    while more:
        running = running_threads(pid)
        elapsed = time.monotonic() - began
        more = bool(running) and elapsed < duration
        for entry in running if more else ():
            if entry not in threads and entry not in refused:
                try:
                    threads[entry] = Thread(int(entry), rate)
                except ProcessLookupError:
                    pass
                except OSError as error:
                    refused[entry] = error
        for thread in threads.values():
            found, missed = thread.drain()
            chains += found
            lost += missed
        if more:
            time.sleep(0.1)
    for thread in threads.values():
        thread.close()
    if refused and not threads:
        sys.exit(f"the kernel refused to sample {pid}: {list(refused.values())}")
    if not threads:
        sys.exit(f"{pid} ended before it could be sampled")
    return [chain for chain in chains if chain], lost, refused, elapsed


def shortfall(lost, refused):
    """What the figures leave out, as lines to print."""
    lines = []
    if lost:
        lines.append(f"warning: {lost} samples were lost, so the figures are too low; lower --rate")
    if refused:
        lines.append(f"warning: {len(refused)} threads could not be sampled and are missing: "
                     f"{next(iter(refused.values()))}")
    return lines


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("pid", type=int)
    parser.add_argument("--duration", type=float, default=20)
    parser.add_argument("--rate", type=int, default=499, help="samples a second of CPU time")
    parser.add_argument("--under", metavar="TEXT",
                        help="count only stacks with a function whose name holds TEXT")
    parser.add_argument("--top", type=int, default=30)
    options = parser.parse_args()
    # Read while the process lives; its symbols can wait until it is sampled.
    images = Images(options.pid)
    chains, lost, refused, elapsed = sampled(options.pid, options.rate, options.duration)
    symbols = Symbols(images)
    names = {address: symbols.name(address) for chain in chains for address in chain}
    written = demangled(set(names.values()))
    names = {address: written[name] for address, name in names.items()}
    stacks = [[names[address] for address in chain] for chain in chains]
    if options.under:
        stacks = [stack for stack in stacks if any(options.under in name for name in stack)]
    scale = 1000 / options.rate / elapsed
    own, total = costs(stacks)
    print(f"{len(stacks)} samples over {elapsed:.0f} s, "
          f"{len(stacks) * scale:.1f} ms/s in user space")
    print("".join(line + "\n" for line in shortfall(lost, refused)), end="")
    for title, counts in (("self", own), ("total", total)):
        print(f"\n{title + ' ms/s':>12}  function")
        for name, count in counts.most_common(options.top):
            print(f"{count * scale:>12.2f}  {name[:150]}")


if __name__ == "__main__":
    main()
