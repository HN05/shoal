#!/usr/bin/env python3
"""Show where a running Shoal daemon's memory sits, without stopping it.

Reads /proc/PID/smaps and splits the resident memory by region: mimalloc's
arenas, which hold the heap; 64 KiB slabs outside them, which another
allocator mapped, such as the libc `malloc` of a release before mimalloc
replaced it for C code; thread stacks; the binary and other files; and the
rest of the anonymous memory.

--holders reads the anonymous regions through /proc/PID/mem and counts the
JSON objects in them by the key path that opens each, such as `release` or
`admin.from`, which names the records that fill the heap. A freed block keeps
its bytes until something reuses it, so the counts cover freed copies too. It
prints key names, never values.

The script needs only Python's standard library, so it also runs where Shoal's
checkout is absent, read from standard input:

  python3 scripts/profile_memory.py
  python3 scripts/profile_memory.py --state-dir /tmp/sandbox/state --holders
  ssh hub python3 -I - --pid 213 --holders < scripts/profile_memory.py
"""
import argparse
import collections
import json
import re
import sys
from pathlib import Path

ARENA_MIN = 256 << 20
SLAB = 64 << 10
# Slabs mapped side by side merge into one mapping.
SLAB_RUN_MAX = 1 << 20
STACK_MIN, STACK_MAX = 2 << 20, 9 << 20
HOLDERS_SHOWN = 30
READ_CHUNK = 64 << 20
OVERLAP = 256
OPENER = re.compile(rb'\{"([a-z_]+)":(?:\{"([a-z_]+)":)?')
ANONYMOUS_NAMES = ("[anon:", "[heap]", "[stack]")
MAPPING = re.compile(r'^([0-9a-f]+)-([0-9a-f]+) (\S+) \S+ \S+ \S+\s*(.*)$')

REGIONS = (
    ("arenas", "mimalloc's arenas (the heap)"),
    ("slabs", "64 KiB slabs outside the arenas"),
    ("stacks", "thread stacks"),
    ("files", "the binary and other files"),
    ("anonymous", "other anonymous memory"),
)


class Mapping:
    def __init__(self, start, end, perms, name):
        self.start, self.end, self.perms, self.name = start, end, perms, name
        self.rss_kib = 0

    @property
    def size(self):
        return self.end - self.start

    @property
    def file(self):
        """Whether a file or a kernel page backs the mapping. The kernel shows
        a named anonymous mapping, such as mimalloc's, as `[anon:NAME]`, and
        the main thread's stack as `[stack]`."""
        return bool(self.name) and not self.name.startswith(ANONYMOUS_NAMES)

    @property
    def anonymous(self):
        return not self.file and self.perms == "rw-p"


def parse_smaps(text):
    """The mappings `text`, a /proc/PID/smaps, lists, with their resident KiB."""
    mappings = []
    for line in text.splitlines():
        if match := MAPPING.match(line):
            mappings.append(Mapping(int(match[1], 16), int(match[2], 16), match[3],
                                    match[4].strip()))
        elif line.startswith("Rss:") and mappings:
            mappings[-1].rss_kib = int(line.split()[1])
    return mappings


def region(mapping):
    """Which of REGIONS `mapping` belongs to. A region with no access, such as
    a guard page, holds nothing resident and goes with the anonymous rest."""
    if mapping.file:
        return "files"
    if not mapping.anonymous:
        return "anonymous"
    if mapping.name == "[stack]":
        return "stacks"
    if mapping.size >= ARENA_MIN:
        return "arenas"
    if (mapping.start % SLAB == 0 and mapping.size % SLAB == 0
            and mapping.size <= SLAB_RUN_MAX):
        return "slabs"
    if STACK_MIN <= mapping.size <= STACK_MAX:
        return "stacks"
    return "anonymous"


def breakdown(mappings):
    """Each region's resident KiB and mapping count, in REGIONS' order."""
    kib, count = collections.Counter(), collections.Counter()
    for mapping in mappings:
        kind = region(mapping)
        kib[kind] += mapping.rss_kib
        count[kind] += 1
    return [(kind, kib[kind], count[kind]) for kind, _ in REGIONS]


def openers(data, end=None):
    """How many JSON objects in `data` open with each key path: the first key,
    and the first key of its value when that is an object too. Only objects
    that open before `end` count."""
    found = collections.Counter()
    for match in OPENER.finditer(data):
        if end is not None and match.start() >= end:
            break
        key = match[1].decode()
        found[f"{key}.{match[2].decode()}" if match[2] else key] += 1
    return found


def holders(pid, mappings):
    """For each region of anonymous memory, the key paths that open the JSON
    objects in it."""
    found = collections.defaultdict(collections.Counter)
    with open(f"/proc/{pid}/mem", "rb", buffering=0) as mem:
        for mapping in mappings:
            if mapping.anonymous and mapping.rss_kib:
                found[region(mapping)].update(mapping_openers(mem, mapping))
    return found


def mapping_openers(mem, mapping):
    """The key paths that open the JSON objects in `mapping`, read from `mem`."""
    found = collections.Counter()
    # Each read runs a little past its chunk, so that an opener across the
    # boundary counts, in the chunk it starts in.
    for at in range(mapping.start, mapping.end, READ_CHUNK):
        mem.seek(at)
        try:
            data = mem.read(min(READ_CHUNK + OVERLAP, mapping.end - at))
        except OSError:
            break
        found.update(openers(data, end=READ_CHUNK))
    return found


def holder_rows(found):
    """The most frequent key paths across regions, each with its count in
    every region of anonymous memory, in REGIONS' order."""
    kinds = [kind for kind, _ in REGIONS if kind != "files"]
    total = sum(found.values(), collections.Counter())
    return kinds, [(key, [found[kind][key] for kind in kinds])
                   for key, _ in total.most_common(HOLDERS_SHOWN)]


def daemon_pid(state_dir):
    """The PID the daemon of `state_dir` wrote to its lock."""
    lock = Path(state_dir) / "daemon.lock"
    try:
        return json.loads(lock.read_text())["pid"]
    except (OSError, ValueError, KeyError):
        sys.exit(f"no running daemon's lock at {lock}; pass --pid")


def status(pid):
    """The process's resident, peak and thread figures from /proc/PID/status."""
    fields = {}
    for line in Path(f"/proc/{pid}/status").read_text().splitlines():
        key, _, value = line.partition(":")
        if key in ("VmRSS", "VmHWM", "RssAnon", "Threads"):
            fields[key] = value.strip()
    return fields


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--pid", type=int, help="the daemon's process ID")
    source.add_argument("--state-dir", default=Path.home() / ".local/state/shoal",
                        help="the daemon's state directory, whose lock names its PID")
    parser.add_argument("--holders", action="store_true",
                        help="count the JSON objects in the heap by their opening keys")
    args = parser.parse_args()
    pid = args.pid or daemon_pid(args.state_dir)
    try:
        mappings = parse_smaps(Path(f"/proc/{pid}/smaps").read_text())
    except OSError as error:
        sys.exit(f"cannot read process {pid}'s memory map: {error}")
    print_breakdown(pid, mappings)
    if args.holders:
        print_holders(holders(pid, mappings))


def print_breakdown(pid, mappings):
    fields = status(pid)
    print(f"process {pid}: " + ", ".join(f"{key} {value}" for key, value in fields.items()))
    names = dict(REGIONS)
    rows = breakdown(mappings)
    for kind, kib, count in rows:
        print(f"{kib >> 10:8} MiB {count:7} maps  {names[kind]}")
    print(f"{sum(kib for _, kib, _ in rows) >> 10:8} MiB in all")


def print_holders(found):
    kinds, rows = holder_rows(found)
    print("\nJSON objects by opening key path:")
    print("".join(f"{kind:>11}" for kind in kinds) + "  key path")
    for key, counts in rows:
        print("".join(f"{count:11}" for count in counts) + f"  {key}")


if __name__ == "__main__":
    main()
