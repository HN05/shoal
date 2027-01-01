#!/usr/bin/env python3
"""Show how full the heap pages of a running Linux daemon are, and how many
threads hold them, without stopping it.

docs/profiling.md says what it reports. It reads the structures of mimalloc
v3 as libmimalloc-sys 0.1.49 builds them for 64-bit Linux, and refuses an
arena that does not look like one."""
import argparse
import collections
import json
import os
import struct
import sys
from pathlib import Path

import profile_memory

SLICE = 64 << 10
BITMAP_FIELDS_AT = 128
PAGE = struct.Struct("<QQHHHBBQQQQQQQQQQIII")
PAGE_META = 120
ARENA = struct.Struct("<QQQQQQQiiQQQQQQQQQQQ")
MEMKIND_ARENA = 7
OS_PAGE = os.sysconf("SC_PAGE_SIZE")
PRESENT = 1 << 63
OWNER_FLAGS = 7
MIB = 1 << 20


class Unreadable(Exception):
    """The memory does not hold the structure expected there."""


class Memory:
    def __init__(self, pid):
        self.mem = open(f"/proc/{pid}/mem", "rb", buffering=0)
        self.pagemap = open(f"/proc/{pid}/pagemap", "rb", buffering=0)

    def read(self, at, size):
        try:
            self.mem.seek(at)
            data = self.mem.read(size)
        except (OSError, OverflowError, ValueError) as error:
            raise Unreadable(f"{at:#x}: {error}") from error
        if len(data) != size:
            raise Unreadable(f"{at:#x}: short read")
        return data

    def resident(self, start, size):
        """Which OS pages from `start` are resident, which reading never changes."""
        self.pagemap.seek(start // OS_PAGE * 8)
        entries = self.pagemap.read(size // OS_PAGE * 8)
        return [bool(entry & PRESENT) for (entry,) in struct.iter_unpack("<Q", entries)]


class Arena:
    def __init__(self, memory, start):
        fields = ARENA.unpack(memory.read(start, ARENA.size))
        self.start, self.slices, self.info_slices = start, fields[5], fields[6]
        self.pages_meta, self.pages = fields[18], fields[19]
        end = start + self.info_slices * SLICE
        if not (0 < self.info_slices < self.slices <= 1 << 18 and self.slices % 512 == 0
                and start < self.pages < self.pages_meta < end
                and int.from_bytes(memory.read(self.pages, 8), "little") * 512 == self.slices):
            raise Unreadable(f"no mimalloc arena at {start:#x}")

    def active(self, memory):
        """The slices that start an active page."""
        bitmap = memory.read(self.pages + BITMAP_FIELDS_AT, self.slices // 8)
        bits = int.from_bytes(bitmap, "little")
        while bits:
            low = bits & -bits
            yield low.bit_length() - 1
            bits ^= low


class Page:
    """An active page whose blocks fill `slices` slices of its arena."""

    def __init__(self, memory, arena, index):
        fields = PAGE.unpack(memory.read(arena.pages_meta + index * PAGE_META, PAGE.size))
        self.owner = fields[0] & ~OWNER_FLAGS
        self.used, self.reserved, self.block_size = fields[2], fields[4], fields[9]
        page_start, slice_index, self.slices, kind = fields[10], *fields[17:20]
        start = arena.start + index * SLICE
        if not (slice_index == index and kind & 0xff == MEMKIND_ARENA and self.block_size
                and start <= page_start < start + SLICE and self.used <= self.reserved
                and 0 < self.slices <= arena.slices - index):
            raise Unreadable(f"inconsistent page {index}")
        self.start, self.first_deferred = start, fields[8] & ~1

    def deferred(self, memory):
        """How many used blocks other threads have freed, which the page
        counts as used until its owner collects them."""
        if not self.first_deferred:
            return 0
        data = memory.read(self.start, self.slices * SLICE)
        count, block = 0, self.first_deferred
        while block and count < self.used:
            at = block - self.start
            if not 0 <= at <= len(data) - 8:
                raise Unreadable(f"inconsistent free list of the page at {self.start:#x}")
            count, block = count + 1, int.from_bytes(data[at:at + 8], "little")
        return count


def arenas(memory, mappings):
    for mapping in mappings:
        if profile_memory.region(mapping) != "arenas":
            continue
        at = mapping.start
        while at < mapping.end:
            try:
                arena = Arena(memory, at)
            except Unreadable:
                break
            yield arena
            at += arena.slices * SLICE


def occupancy(resident, used, deferred, block_size):
    """The `resident` bytes of a page by use. Block rounding and deferred
    frees count as occupied."""
    occupied = min(resident, used * block_size)
    return {"active_pages": resident, "occupied": occupied,
            "deferred_frees": occupied - min(resident, (used - deferred) * block_size),
            "unused_on_partial" if used else "unused_on_empty": resident - occupied}


def sample(pid):
    """Resident bytes of the arenas by what they hold."""
    memory = Memory(pid)
    mappings = profile_memory.parse_smaps(Path(f"/proc/{pid}/smaps").read_text())
    found = collections.Counter()
    classes, owners = collections.Counter(), collections.Counter()
    for arena in arenas(memory, mappings):
        resident = memory.resident(arena.start, arena.slices * SLICE)
        per_slice = SLICE // OS_PAGE
        found["arenas"] += sum(resident) * OS_PAGE
        for index in arena.active(memory):
            try:
                page = Page(memory, arena, index)
                deferred = page.deferred(memory)
            except Unreadable:
                found["inconsistent_pages"] += 1
                continue
            held = sum(resident[index * per_slice:(index + page.slices) * per_slice]) * OS_PAGE
            shares = occupancy(held, page.used, deferred, page.block_size)
            found.update(shares)
            unused = held - shares["occupied"]
            classes[page.block_size] += unused
            owners[page.owner] += unused
    abandoned = owners.pop(0, 0)
    found["unused"] = found["unused_on_partial"] + found["unused_on_empty"]
    found["unused_abandoned"] = abandoned
    return {"rss": sum(mapping.rss_kib for mapping in mappings) << 10,
            "threads": len(os.listdir(f"/proc/{pid}/task")),
            "heaps": len(owners), **found,
            "size_classes": dict(classes.most_common(8))}


SHOWN = ("rss", "arenas", "active_pages", "occupied", "unused", "unused_on_empty",
         "unused_on_partial", "unused_abandoned",
         "deferred_frees")


def shown(found):
    return " ".join([f"threads={found['threads']}", f"heaps={found['heaps']}",
                     *(f"{name}={found.get(name, 0) / MIB:.1f}" for name in SHOWN),
                     f"inconsistent_pages={found.get('inconsistent_pages', 0)}"])


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--pid", type=int, required=True)
    parser.add_argument("--json", action="store_true")
    options = parser.parse_args()
    found = sample(options.pid)
    if not found.get("arenas"):
        sys.exit("found no mimalloc arena of the expected layout")
    print(json.dumps(found) if options.json else shown(found))


if __name__ == "__main__":
    main()
