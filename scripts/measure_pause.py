#!/usr/bin/env python3
"""Measure what a pause frees on this Mac: how much of a stopped process
group's memory leaves RAM, how fast, and how long it takes to use again, and
how soon memory pressure shows as another process grows.

Memory the compressor holds leaves the process's resident memory but still
takes RAM. What a pause frees is what the resident memory lost less what the
compressor gained. The compressor and swap are the whole Mac's, so other work
shows in them too.

It holds up to twice --mib and lets go at the kernel's first pressure
warning. Run it through shoal run, on a Mac with that much memory free:

  shoal run -- python3 scripts/measure_pause.py --mib 1024"""
import argparse
import ctypes
import json
import os
import re
import signal
import subprocess
import sys
import time

MIB = 1 << 20
NORMAL = 1
LEVEL = "kern.memorystatus_vm_pressure_level"

# Random pages, as the compressor would shrink the zeroes to nothing. It
# prints how long each pass over them takes.
HOLDER = """
import os, sys, time
size, share = int(sys.argv[1]), float(sys.argv[2])
held = bytearray(size)
page = os.sysconf("SC_PAGE_SIZE")
random = int(page * share)
for at in range(0, size, page):
    held[at:at + random] = os.urandom(random)
print("ready", flush=True)
for _ in sys.stdin:
    start = time.monotonic()
    for at in range(0, size, page):
        held[at] ^= 1
    print(time.monotonic() - start, flush=True)
"""


def sysctl(name):
    libc = ctypes.CDLL(None)
    value, size = ctypes.c_int(), ctypes.c_size_t(ctypes.sizeof(ctypes.c_int))
    if libc.sysctlbyname(name.encode(), ctypes.byref(value), ctypes.byref(size), None, 0) != 0:
        raise OSError(f"sysctl {name} failed")
    return value.value


def printed(*command):
    return subprocess.run(command, capture_output=True, text=True, check=True).stdout


def resident(pid):
    return int(printed("ps", "-o", "rss=", "-p", str(pid))) * 1024


def compressor(vm_stat):
    """The bytes of RAM the compressor takes, as `vm_stat` prints them."""
    page = re.search(r"page size of (\d+) bytes", vm_stat)
    pages = re.search(r"^Pages occupied by compressor:\s+(\d+)", vm_stat, re.MULTILINE)
    if page is None or pages is None:
        raise ValueError(f"vm_stat names no compressor pages: {vm_stat}")
    return int(page[1]) * int(pages[1])


def swapped(swapusage):
    """The bytes in swap, as `sysctl vm.swapusage` prints them."""
    used = re.search(r"used = (\d+(?:\.\d+)?)M", swapusage)
    if used is None:
        raise ValueError(f"sysctl names no used swap: {swapusage}")
    return int(float(used[1]) * MIB)


class Holder:
    """A process group that holds `size` bytes, `share` of each page random."""

    def __init__(self, size, share):
        self.process = subprocess.Popen(
            [sys.executable, "-c", HOLDER, str(size), str(share)], text=True,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, start_new_session=True)
        self.process.stdout.readline()

    def touch(self):
        self.process.stdin.write("\n")
        self.process.stdin.flush()
        return float(self.process.stdout.readline())

    def signal(self, number):
        os.killpg(self.process.pid, number)

    def end(self):
        self.signal(signal.SIGCONT)
        self.signal(signal.SIGKILL)
        self.process.wait()
        self.process.stdin.close()
        self.process.stdout.close()


def followed(paused, seconds, started):
    """What the paused process keeps in RAM each second, beside what the
    compressor and swap hold, until a warning."""
    readings = []
    while time.monotonic() - started < seconds:
        level = sysctl(LEVEL)
        readings.append({"seconds": round(time.monotonic() - started, 1),
                         "resident_mib": resident(paused.process.pid) // MIB,
                         "compressor_mib": compressor(printed("vm_stat")) // MIB,
                         "swapped_mib": swapped(printed("sysctl", "-n", "vm.swapusage")) // MIB,
                         "level": level})
        if level > NORMAL:
            break
        time.sleep(1)
    return readings


def measure(mib, seconds, share):
    if sysctl(LEVEL) > NORMAL:
        raise SystemExit("This Mac is already under memory pressure.")
    size = mib * MIB
    paused = Holder(size, share)
    growing = []
    try:
        warm = paused.touch()
        paused.signal(signal.SIGSTOP)
        started = time.monotonic()
        alone = followed(paused, seconds, started)
        grown_from = time.monotonic()
        for _ in range(8):
            if sysctl(LEVEL) > NORMAL:
                break
            growing.append(Holder(size // 8, share))
        grown_in = time.monotonic() - grown_from
        beside = followed(paused, seconds, time.monotonic())
        for holder in growing:
            holder.end()
        growing = []
        paused.signal(signal.SIGCONT)
        again = paused.touch()
    finally:
        for holder in [paused, *growing]:
            holder.end()
    return {"mib": mib, "random_share": share, "paused_alone": alone,
            "growth_took_seconds": round(grown_in, 2), "paused_beside_growth": beside,
            "touch_seconds": {"before": round(warm, 3), "after": round(again, 3)}}


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--mib", type=int, default=1024, help="the memory the paused process holds")
    parser.add_argument("--seconds", type=int, default=15, help="how long to follow each phase")
    parser.add_argument("--random-share", type=float, default=0.5,
                        help="the share of each page the compressor cannot shrink")
    options = parser.parse_args(argv)
    if sys.platform != "darwin":
        parser.error("it measures macOS")
    print(json.dumps(measure(options.mib, options.seconds, options.random_share), indent=2))


if __name__ == "__main__":
    main(sys.argv[1:])
