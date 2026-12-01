#!/usr/bin/env python3
"""Fail a terminal handoff after replacing, losing or retaining its session."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time

root = Path(os.environ.get("HANDOFF_TEST_ROOT", os.environ["HOME"]))


def placing_demo():
    """Whether the daemon's worker that places a demo runs this."""
    parent = subprocess.run(
        ["ps", "-o", "args=", "-p", str(os.getppid())], capture_output=True, text=True
    ).stdout
    return "place-demo" in parent.split()


# The test gives a demo's handoff its settings as files, since the daemon's
# worker places the demo; neither the daemon's sweep nor another start reads
# them.
settings = {
    name: (root / file).read_text()
    for name, file in (("HANDOFF_FAIL", "handoff-fail"), ("HANDOFF_AFTER", "handoff-after"))
    if (root / file).exists()
} if placing_demo() else os.environ
record = root / "handoff-session.json"
args = sys.argv[1:]
with (root / "handoff-calls.jsonl").open("a") as calls:
    calls.write(json.dumps(args) + "\n")
if args[0] == "list":
    if record.exists():
        fields = json.loads(record.read_text())
        # Only the failed handoff's own cleanup pauses: the daemon's session
        # sweep lists sessions too, without the ownership lock the test checks.
        if ("HANDOFF_FAIL" in settings and (root / "handoff-pause-cleanup").exists()
                and (root / "handoff-failed").exists()):
            (root / "handoff-pause-cleanup").unlink()
            (root / "handoff-cleanup-paused").touch()
            deadline = time.monotonic() + 120
            while not (root / "handoff-cleanup-release").exists():
                if time.monotonic() >= deadline:
                    sys.exit("handoff cleanup hang guard")
                time.sleep(0.01)
        print("\t".join(f"{key}={value}" for key, value in fields.items()))
elif args[0] == "version":
    (root / "handoff-version-called").touch()
    print(f"socket_dir\t{root / 'zmx'}")
elif args[0] == "run":
    fields = {"name": args[1], "pid": "100", "created": "1"}
    if settings.get("HANDOFF_AFTER") == "unknown":
        fields.pop("created")
    record.write_text(json.dumps(fields))
elif args[0] == settings.get("HANDOFF_FAIL"):
    (root / "handoff-failed").touch()
    after = settings["HANDOFF_AFTER"]
    if after == "gone":
        record.unlink()
    elif after in ("pid", "created"):
        fields = json.loads(record.read_text())
        fields[after] = "200" if after == "pid" else "2"
        record.write_text(json.dumps(fields))
    print("handoff failed", file=sys.stderr)
    sys.exit(1)
elif args[0] == "kill":
    record.unlink()
elif args[0] == "set":
    if not record.exists():
        sys.exit("session not found")
    fields = json.loads(record.read_text())
    for assignment in args[2:]:
        key, value = assignment.split("=", 1)
        if value:
            fields[key] = value
        else:
            fields.pop(key, None)
    record.write_text(json.dumps(fields))
else:
    sys.exit(1)
