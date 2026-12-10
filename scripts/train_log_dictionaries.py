"""Train the zstd dictionaries that the store's change log compresses its
bodies against, as `docs/design/daemon.md`, under Change log, says.

Each argument names a class and the new dictionary's ID, as `journal=4`.
IDs are never reused, since a store keeps every dictionary an entry names.
The samples of today's shapes are public to this repository: the record
pins' golden samples for state entries, the journal's for journal entries,
the hunks of this repository's own history, a commit's as one entry, for
edits, and the usage pin's samples with their counts varied for usage. Each
is encoded
as MessagePack with named fields, as the store encodes a body. The script
runs `zstd --train` and writes `<class>-<id>.zdict` beside the store's log
code, which then ships it."""
import json
import random
import re
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates/shoal-store/src/log/dictionaries"
RECORDS = "crates/*/tests/fixtures/records/*.samples.json"
JOURNAL = "log.journal"
EDITS = "log.edit"
USAGE = "log.usage"
# A dictionary holds a tenth of what its samples hold, as zstd advises, up
# to this many bytes.
LARGEST = 16384
# How many commits of history give edits.
COMMITS = 400
# How many usage records each of the usage pin's samples gives.
USAGE_VARIANTS = 250
HUNK = re.compile(r"^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,(\d+))? @@")


def packed(value):
    """*value*, decoded from JSON, as MessagePack in the smallest form
    of each value, as `rmp-serde` writes it."""
    if value is None:
        return b"\xc0"
    if value is True:
        return b"\xc3"
    if value is False:
        return b"\xc2"
    if isinstance(value, int):
        return packed_int(value)
    if isinstance(value, float):
        return b"\xcb" + struct.pack(">d", value)
    if isinstance(value, str):
        return packed_str(value)
    if isinstance(value, list):
        return sized(len(value), 0x90, 0xdc, 0xdd) + b"".join(map(packed, value))
    if isinstance(value, dict):
        return sized(len(value), 0x80, 0xde, 0xdf) + b"".join(
            packed_str(key) + packed(item) for key, item in value.items())
    raise TypeError(f"no MessagePack for {value!r}")


def packed_int(value):
    if 0 <= value < 0x80:
        return bytes([value])
    if -32 <= value < 0:
        return struct.pack(">b", value)
    if value >= 0:
        for tag, form, limit in ((0xcc, ">B", 1 << 8), (0xcd, ">H", 1 << 16),
                                 (0xce, ">I", 1 << 32)):
            if value < limit:
                return bytes([tag]) + struct.pack(form, value)
        return b"\xcf" + struct.pack(">Q", value)
    for tag, form, limit in ((0xd0, ">b", 1 << 7), (0xd1, ">h", 1 << 15), (0xd2, ">i", 1 << 31)):
        if value >= -limit:
            return bytes([tag]) + struct.pack(form, value)
    return b"\xd3" + struct.pack(">q", value)


def packed_str(text):
    data = text.encode()
    if len(data) < 32:
        return bytes([0xa0 | len(data)]) + data
    for tag, form, limit in ((0xd9, ">B", 1 << 8), (0xda, ">H", 1 << 16)):
        if len(data) < limit:
            return bytes([tag]) + struct.pack(form, len(data)) + data
    return b"\xdb" + struct.pack(">I", len(data)) + data


def sized(length, fix, tag16, tag32):
    if length < 16:
        return bytes([fix | length])
    if length < 1 << 16:
        return bytes([tag16]) + struct.pack(">H", length)
    return bytes([tag32]) + struct.pack(">I", length)


def pinned(pattern):
    """The golden samples of each pinned column whose file name holds
    *pattern*, or of every other column when *pattern* is `None`."""
    found = []
    for path in sorted(ROOT.glob(RECORDS)):
        pins = (JOURNAL, EDITS, USAGE)
        if pattern is None and any(pin in path.name for pin in pins):
            continue
        if pattern is not None and pattern not in path.name:
            continue
        found += json.loads(path.read_text())
    return found


def edits():
    """An edit entry of each commit of this repository's recent history,
    its hunks numbered in order, in the shape the store records one tool
    call's edits."""
    history = subprocess.run(
        ["git", "-C", str(ROOT), "log", "-p", "--no-merges", "-U0", "--format=%x00",
         f"-n{COMMITS}", "--", "crates", "docs", "scripts"],
        capture_output=True, text=True, check=True, errors="replace").stdout
    found, file, hunk, number = [], None, None, 0
    for line in history.splitlines():
        if line.startswith("\0"):
            found.append({"turn": 1, "files": []})
            file, hunk = None, None
        elif line.startswith("+++ "):
            file = None
            if line.startswith("+++ b/") and found:
                file = {"path": line[6:], "kind": "text", "edits": []}
                found[-1]["files"].append(file)
        elif line.startswith("@@") and file:
            match = HUNK.match(line)
            start = int(match.group(2)) - 1
            end = start + int(match.group(3) or 1)
            number += 1
            hunk = {"before": int(match.group(1)), "lines": {"start": start, "end": end}}
            file["edits"].append({"number": number, "author": "agent", "hunk": hunk})
        elif hunk and line.startswith("-") and not line.startswith("---"):
            hunk.setdefault("removed", []).append(line[1:])
        elif hunk and line.startswith("+"):
            hunk.setdefault("added", []).append(line[1:])
    return [entry for entry in found if entry["files"]]


def usages():
    """Usage records in the shapes of the usage pin's samples, each with
    its turn, response ID and token counts varied as a session's
    responses vary them."""
    generator = random.Random(0)
    found = []
    for sample in pinned(USAGE):
        for _ in range(USAGE_VARIANTS):
            record = json.loads(json.dumps(sample))
            if "turn" in record:
                record["turn"] = generator.randrange(1, 200)
            if "response" in record:
                record["response"] = "msg_01" + "".join(
                    generator.choice("ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz123456789")
                    for _ in range(22))
            record["tokens"] = {
                "uncached": generator.randrange(0, 5000),
                "cache_read": generator.randrange(0, 200_000),
                "cache_write_5m": generator.randrange(0, 20_000),
                "cache_write_1h": generator.randrange(0, 20_000),
                "output": generator.randrange(0, 8000),
                "reasoning": generator.randrange(0, 2000),
            }
            found.append(record)
    return found


SAMPLES = {
    "state": lambda: pinned(None),
    "journal": lambda: pinned(JOURNAL),
    "edit": edits,
    "usage": usages,
}


def train(name, identifier):
    """Train the dictionary of the class *name* under *identifier*."""
    samples = [packed(sample) for sample in SAMPLES[name]()]
    size = min(LARGEST, sum(map(len, samples)) // 10)
    with tempfile.TemporaryDirectory() as directory:
        for index, sample in enumerate(samples):
            Path(directory, f"{index}.msgpack").write_bytes(sample)
        output = OUTPUT / f"{name}-{identifier}.zdict"
        subprocess.run(
            ["zstd", "--train", "-q", "-r", directory, "-o", str(output),
             f"--maxdict={size}", f"--dictID={identifier}"], check=True)
    print(f"{output.relative_to(ROOT)}: {len(samples)} samples")


def main():
    for argument in sys.argv[1:]:
        name, _, identifier = argument.partition("=")
        if name not in SAMPLES or not identifier.isdigit():
            sys.exit(f"usage: {sys.argv[0]} CLASS=ID..., with a class of {', '.join(SAMPLES)}")
        train(name, int(identifier))


if __name__ == "__main__":
    main()
